use ab_math::normalize_math_for_verification;

// 한글 자모 테이블 (초성 19, 중성 21, 종성 28)
const CHO: [char; 19] = [
    'ㄱ', 'ㄲ', 'ㄴ', 'ㄷ', 'ㄸ', 'ㄹ', 'ㅁ', 'ㅂ', 'ㅃ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅉ', 'ㅊ', 'ㅋ',
    'ㅌ', 'ㅍ', 'ㅎ',
];
const JUNG: [char; 21] = [
    'ㅏ', 'ㅐ', 'ㅑ', 'ㅒ', 'ㅓ', 'ㅔ', 'ㅕ', 'ㅖ', 'ㅗ', 'ㅘ', 'ㅙ', 'ㅚ', 'ㅛ', 'ㅜ', 'ㅝ', 'ㅞ',
    'ㅟ', 'ㅠ', 'ㅡ', 'ㅢ', 'ㅣ',
];
const JONG: [char; 28] = [
    '\0', 'ㄱ', 'ㄲ', 'ㄳ', 'ㄴ', 'ㄵ', 'ㄶ', 'ㄷ', 'ㄹ', 'ㄺ', 'ㄻ', 'ㄼ', 'ㄽ', 'ㄾ', 'ㄿ', 'ㅀ',
    'ㅁ', 'ㅂ', 'ㅄ', 'ㅅ', 'ㅆ', 'ㅇ', 'ㅈ', 'ㅊ', 'ㅋ', 'ㅌ', 'ㅍ', 'ㅎ',
];

#[derive(Debug, Clone, Copy)]
struct Syllable {
    cho: usize,
    jung: usize,
    jong: usize,
}

fn decompose_syllable(ch: char) -> Option<Syllable> {
    let cp = ch as u32;
    if !(0xAC00..=0xD7A3).contains(&cp) {
        return None;
    }
    let idx = (cp - 0xAC00) as usize;
    Some(Syllable {
        cho: idx / (21 * 28),
        jung: (idx % (21 * 28)) / 28,
        jong: idx % 28,
    })
}

fn compose_syllable(s: Syllable) -> char {
    let cp = 0xAC00u32 + (s.cho as u32) * 21 * 28 + (s.jung as u32) * 28 + (s.jong as u32);
    char::from_u32(cp).unwrap_or(' ')
}

/// 한국어 6단 경량 G2P:
/// ① 구개음화 → ② 유음화 → ③ 겹받침 대표음 단순화 → ④ 비음화 → ⑤ 경음화 → ⑥ 단순 연음
pub fn apply_korean_g2p(input: &str) -> String {
    let normalized = normalize_math_for_verification(input);
    let mut chars: Vec<char> = normalized
        .chars()
        .filter(|c| c.is_alphanumeric() || ('가'..='힣').contains(c))
        .collect();

    let mut syls: Vec<Option<Syllable>> = chars.iter().map(|&c| decompose_syllable(c)).collect();
    let len = syls.len();

    for i in 0..len {
        let Some(mut cur) = syls[i] else { continue };

        // ③ 겹받침 대표음 단순화 (음절말 및 자음 앞)
        let next_is_vowel_onset = i + 1 < len
            && syls[i + 1].map_or(false, |n| n.cho == 11); // 'ㅇ'
        if !next_is_vowel_onset {
            cur.jong = match cur.jong {
                3 | 9 => 1,   // ㄳ/ㄺ -> ㄱ
                5 | 6 => 4,   // ㄵ/ㄶ -> ㄴ
                10 => 16,     // ㄻ -> ㅁ
                11 | 12 | 13 | 15 => 8, // ㄼ/ㄽ/ㄾ/ㅀ -> ㄹ
                14 => 17,     // ㄿ -> ㅂ
                18 => 17,     // ㅄ -> ㅂ
                _ => cur.jong,
            };
        }

        if i + 1 < len {
            if let Some(mut nxt) = syls[i + 1] {
                // ① 구개음화: ㄷ(7)/ㅌ(25) + 이(ㅇ=11, ㅣ=20) -> 지(12)/치(14)
                if nxt.cho == 11 && nxt.jung == 20 {
                    if cur.jong == 7 {
                        cur.jong = 0;
                        nxt.cho = 12;
                    } else if cur.jong == 25 {
                        cur.jong = 0;
                        nxt.cho = 14;
                    }
                }

                // ② 유음화: ㄴ(4)+ㄹ(5) 또는 ㄹ(8)+ㄴ(2) -> ㄹ+ㄹ
                if cur.jong == 4 && nxt.cho == 5 {
                    cur.jong = 8;
                } else if cur.jong == 8 && nxt.cho == 2 {
                    nxt.cho = 5;
                }

                // ④ 비음화: ㄱ/ㄷ/ㅂ 계열 + ㄴ(2)/ㅁ(6)/ㄹ(5) -> ㅇ(21)/ㄴ(4)/ㅁ(16) (+ ㄹ->ㄴ)
                let cur_obstruent_group = match cur.jong {
                    1 | 2 | 24 => Some(21),         // ㄱ/ㄲ/ㅋ -> ㅇ
                    7 | 19 | 20 | 22 | 23 | 25 => Some(4), // ㄷ/ㅅ/ㅆ/ㅈ/ㅊ/ㅌ -> ㄴ
                    17 | 26 => Some(16),            // ㅂ/ㅍ -> ㅁ
                    _ => None,
                };
                if let Some(nasal_jong) = cur_obstruent_group {
                    if matches!(nxt.cho, 2 | 6) {
                        cur.jong = nasal_jong;
                    } else if nxt.cho == 5 {
                        // ㄱ/ㅂ + ㄹ -> ㅇ/ㅁ + ㄴ (예: 독립 -> 동닙)
                        cur.jong = nasal_jong;
                        nxt.cho = 2;
                    }
                }

                // ⑤ 경음화: 장애음 받침(ㄱ/ㄷ/ㅂ) + 평음(ㄱ/ㄷ/ㅂ/ㅅ/ㅈ) -> ㄲ/ㄸ/ㅃ/ㅆ/ㅉ
                if matches!(cur.jong, 1 | 2 | 7 | 17 | 19 | 20 | 22 | 23 | 24 | 25 | 26) {
                    nxt.cho = match nxt.cho {
                        0 => 1,   // ㄱ -> ㄲ
                        3 => 4,   // ㄷ -> ㄸ
                        7 => 8,   // ㅂ -> ㅃ
                        9 => 10,  // ㅅ -> ㅆ
                        12 => 13, // ㅈ -> ㅉ
                        _ => nxt.cho,
                    };
                }

                // ⑥ 단순 연음: 받침 + ㅇ(11)
                if cur.jong != 0 && cur.jong != 21 && nxt.cho == 11 {
                    let moved_cho = match cur.jong {
                        1 => Some(0),
                        2 => Some(1),
                        4 => Some(2),
                        7 => Some(3),
                        8 => Some(5),
                        16 => Some(6),
                        17 => Some(7),
                        19 => Some(9),
                        20 => Some(10),
                        22 => Some(12),
                        23 => Some(14),
                        24 => Some(15),
                        25 => Some(16),
                        26 => Some(17),
                        _ => None,
                    };
                    if let Some(mc) = moved_cho {
                        cur.jong = 0;
                        nxt.cho = mc;
                    }
                }

                syls[i + 1] = Some(nxt);
            }
        }
        syls[i] = Some(cur);
    }

    for i in 0..len {
        if let Some(s) = syls[i] {
            chars[i] = compose_syllable(s);
        }
    }
    chars.into_iter().collect()
}

pub fn to_jamo_vec(text: &str) -> Vec<char> {
    let mut out = Vec::new();
    for ch in text.chars() {
        if let Some(s) = decompose_syllable(ch) {
            out.push(CHO[s.cho]);
            out.push(JUNG[s.jung]);
            if s.jong != 0 {
                out.push(JONG[s.jong]);
            }
        } else if ch.is_alphanumeric() {
            out.push(ch.to_ascii_lowercase());
        }
    }
    out
}

fn levenshtein(a: &[char], b: &[char]) -> usize {
    let (m, n) = (a.len(), b.len());
    if m == 0 {
        return n;
    }
    if n == 0 {
        return m;
    }
    let mut prev: Vec<usize> = (0..=n).collect();
    let mut curr = vec![0usize; n + 1];
    for i in 1..=m {
        curr[0] = i;
        for j in 1..=n {
            let cost = if a[i - 1] == b[j - 1] { 0 } else { 1 };
            curr[j] = (prev[j] + 1)
                .min(curr[j - 1] + 1)
                .min(prev[j - 1] + cost);
        }
        std::mem::swap(&mut prev, &mut curr);
    }
    prev[n]
}

/// 한영 혼용 경량 외래어 음차 보조 변환
pub fn transliterate_latin_to_korean_approx(text: &str) -> String {
    let mut s = text.to_string();
    let table = [
        ("ai", "에이아이"),
        ("gpu", "지피유"),
        ("cpu", "씨피유"),
        ("ram", "램"),
        ("pdf", "피디에프"),
        ("epub", "이펍"),
        ("api", "에이피아이"),
        ("tts", "티티에스"),
        ("llm", "엘엘엠"),
    ];
    let lower = s.to_lowercase();
    s = lower;
    for (en, ko) in table {
        s = s.replace(en, ko);
    }
    s
}

pub fn latin_ratio(text: &str) -> f64 {
    let total = text.chars().filter(|c| !c.is_whitespace()).count().max(1);
    let latin = text.chars().filter(|c| c.is_ascii_alphabetic()).count();
    latin as f64 / total as f64
}

#[derive(Debug, Clone, Copy)]
pub struct CerMetrics {
    pub full_jamo_cer: f64,
    pub tail_jamo_cer: f64,
    pub is_code_switched: bool,
}

/// G2P 적용 자모 NFD CER (한영 혼용 보정 + 말꼬리 4음절 CER 동시 산출)
pub fn compute_g2p_jamo_cer_detailed(reference: &str, hypothesis: &str) -> CerMetrics {
    let ref_g2p = apply_korean_g2p(reference);
    let hyp_g2p = apply_korean_g2p(hypothesis);
    let raw_cer = jamo_cer_pair(&ref_g2p, &hyp_g2p);

    let is_code_switched = latin_ratio(reference) >= 0.10;
    let full_jamo_cer = if is_code_switched {
        let ref_tr = apply_korean_g2p(&transliterate_latin_to_korean_approx(reference));
        let hyp_tr = apply_korean_g2p(&transliterate_latin_to_korean_approx(hypothesis));
        raw_cer.min(jamo_cer_pair(&ref_tr, &hyp_tr))
    } else {
        raw_cer
    };

    // 말꼬리 마지막 4음절 비교
    let ref_tail: String = ref_g2p
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let hyp_tail: String = hyp_g2p
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    let tail_jamo_cer = jamo_cer_pair(&ref_tail, &hyp_tail);

    CerMetrics {
        full_jamo_cer,
        tail_jamo_cer,
        is_code_switched,
    }
}

pub fn compute_g2p_jamo_cer(reference: &str, hypothesis: &str) -> f64 {
    compute_g2p_jamo_cer_detailed(reference, hypothesis).full_jamo_cer
}

fn jamo_cer_pair(ref_s: &str, hyp_s: &str) -> f64 {
    let a = to_jamo_vec(ref_s);
    let b = to_jamo_vec(hyp_s);
    if a.is_empty() && b.is_empty() {
        return 0.0;
    }
    levenshtein(&a, &b) as f64 / a.len().max(1) as f64
}
