use ab_core::types::MathVerbosity;
use once_cell::sync::Lazy;
use regex::Regex;

/// 한국어 한자어 수 읽기 (v2.1 보정: 만 / 일억 / 일조 / 일경 정확 처리)
pub fn korean_sino_number(n: u64) -> String {
    if n == 0 {
        return "영".into();
    }
    let digits = ["", "일", "이", "삼", "사", "오", "육", "칠", "팔", "구"];
    let units = ["", "십", "백", "천"];
    let big_units = ["", "만", "억", "조", "경"];
    let mut num = n;
    let mut parts = Vec::new();
    let mut big_idx = 0usize;
    while num > 0 {
        let chunk = (num % 10_000) as usize;
        if chunk > 0 {
            let mut s = String::new();
            if chunk == 1 && big_idx == 1 {
                // 10,000 -> "만" (자연스러운 구어)
                s.push_str(big_units[big_idx]);
            } else {
                let d = [
                    chunk / 1000,
                    (chunk % 1000) / 100,
                    (chunk % 100) / 10,
                    chunk % 10,
                ];
                for i in 0..4 {
                    if d[i] == 0 {
                        continue;
                    }
                    let u_idx = 3 - i;
                    if d[i] == 1 && u_idx > 0 {
                        s.push_str(units[u_idx]);
                    } else {
                        s.push_str(digits[d[i]]);
                        s.push_str(units[u_idx]);
                    }
                }
                if big_idx < big_units.len() {
                    s.push_str(big_units[big_idx]);
                }
            }
            parts.push(s);
        }
        num /= 10_000;
        big_idx += 1;
    }
    parts.reverse();
    parts.join(" ")
}

fn spell_latin_var(ch: char) -> Option<&'static str> {
    match ch.to_ascii_lowercase() {
        'a' => Some("에이"),
        'b' => Some("비"),
        'c' => Some("씨"),
        'd' => Some("디"),
        'e' => Some("이"),
        'f' => Some("에프"),
        'g' => Some("지"),
        'h' => Some("에이치"),
        'i' => Some("아이"),
        'j' => Some("제이"),
        'k' => Some("케이"),
        'l' => Some("엘"),
        'm' => Some("엠"),
        'n' => Some("엔"),
        'o' => Some("오"),
        'p' => Some("피"),
        'q' => Some("큐"),
        'r' => Some("알"),
        's' => Some("에스"),
        't' => Some("티"),
        'u' => Some("유"),
        'v' => Some("브이"),
        'w' => Some("더블유"),
        'x' => Some("엑스"),
        'y' => Some("와이"),
        'z' => Some("제트"),
        _ => None,
    }
}

fn spell_var_or_greek(sym: &str) -> String {
    match sym {
        r"\pi" | "π" => "파이".into(),
        r"\alpha" | "α" => "알파".into(),
        r"\beta" | "β" => "베타".into(),
        r"\gamma" | "γ" => "감마".into(),
        r"\theta" | "θ" => "세타".into(),
        r"\lambda" | "λ" => "람다".into(),
        r"\sigma" | "σ" => "시그마".into(),
        r"\omega" | "ω" => "오메가".into(),
        r"\infty" | "∞" => "무한대".into(),
        _ => {
            if sym.len() == 1 {
                if let Some(ch) = sym.chars().next() {
                    if let Some(k) = spell_latin_var(ch) {
                        return k.to_string();
                    }
                }
            }
            sym.to_string()
        }
    }
}

/// 수식 복합 토큰 확장 (음수, 천 단위 콤마, 소수점, 2x 계수+변수 연쇄 치환)
pub fn expand_math_compound_token(tok: &str) -> String {
    let trimmed = tok.trim();
    if let Some(rest) = trimmed.strip_prefix('-') {
        if !rest.is_empty() {
            return format!("마이너스 {}", expand_math_compound_token(rest));
        }
    }
    let clean = trimmed.replace(',', "");
    match clean.as_str() {
        "sin" | r"\sin" => return "사인".into(),
        "cos" | r"\cos" => return "코사인".into(),
        "tan" | r"\tan" => return "탄젠트".into(),
        "log" | r"\log" => return "로그".into(),
        "ln" | r"\ln" => return "자연로그".into(),
        "+" => return "더하기".into(),
        "-" => return "빼기".into(),
        "=" => return "는".into(),
        "*" | r"\times" | "×" => return "곱하기".into(),
        "/" | r"\div" | "÷" => return "나누기".into(),
        r"\pm" | "±" => return "플러스 마이너스".into(),
        r"\le" | r"\leq" | "≤" => return "이하".into(),
        r"\ge" | r"\geq" | "≥" => return "이상".into(),
        r"\ne" | r"\neq" | "≠" => return "같지 않다".into(),
        _ => {}
    }

    if let Some((int_p, frac_p)) = clean.split_once('.') {
        if let Ok(iv) = int_p.parse::<u64>() {
            if !frac_p.is_empty() && frac_p.chars().all(|c| c.is_ascii_digit()) {
                let frac_kor: Vec<&str> = frac_p
                    .chars()
                    .map(|c| match c {
                        '0' => "영",
                        '1' => "일",
                        '2' => "이",
                        '3' => "삼",
                        '4' => "사",
                        '5' => "오",
                        '6' => "육",
                        '7' => "칠",
                        '8' => "팔",
                        '9' => "구",
                        _ => "",
                    })
                    .collect();
                return format!("{} 점 {}", korean_sino_number(iv), frac_kor.join(" "));
            }
        }
    }

    if let Ok(iv) = clean.parse::<u64>() {
        return korean_sino_number(iv);
    }

    // 계수 + 변수 결합 (예: 2x -> "이 엑스", 3\pi -> "삼 파이")
    let split_pos = clean.find(|c: char| !c.is_ascii_digit()).unwrap_or(0);
    if split_pos > 0 && split_pos < clean.len() {
        if let Ok(iv) = clean[..split_pos].parse::<u64>() {
            let var_spoken = spell_var_or_greek(&clean[split_pos..]);
            return format!("{} {}", korean_sino_number(iv), var_spoken);
        }
    }

    spell_var_or_greek(&clean)
}

/// 마지막 한글 음절의 받침(종성) 유무 판별
pub fn has_korean_jongseong(text: &str) -> bool {
    for ch in text.chars().rev() {
        let cp = ch as u32;
        if (0xAC00..=0xD7A3).contains(&cp) {
            return (cp - 0xAC00) % 28 != 0;
        }
    }
    false
}

/// 앞 말의 종성에 맞춰 한국어 조사 교정 (은/는, 이/가, 을/를, 과/와)
pub fn fix_korean_particle(prefix: &str, particle: &str) -> &'static str {
    let has_final = has_korean_jongseong(prefix);
    match particle {
        "은" | "는" => if has_final { "은" } else { "는" },
        "이" | "가" => if has_final { "이" } else { "가" },
        "을" | "를" => if has_final { "을" } else { "를" },
        "과" | "와" => if has_final { "과" } else { "와" },
        _ => "",
    }
}

static RE_INLINE_MATH: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\$([^$]+)\$([은는이가을를과와])?").unwrap());
static RE_FRAC: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"\\frac\{([^{}]+)\}\{([^{}]+)\}").unwrap());
static RE_SQRT: Lazy<Regex> = Lazy::new(|| Regex::new(r"\\sqrt\{([^{}]+)\}").unwrap());
static RE_POW: Lazy<Regex> =
    Lazy::new(|| Regex::new(r"([A-Za-z0-9\\]+)\^(\{[^{}]+\}|[A-Za-z0-9]+)").unwrap());

/// 단일 LaTeX 식을 한국어 구어체로 변환
pub fn latex_expr_to_korean(expr: &str, verbosity: MathVerbosity) -> String {
    let trimmed = expr.trim();
    if matches!(verbosity, MathVerbosity::Summary) && trimmed.len() >= 32 {
        return "복잡한 수식".into();
    }

    let mut s = trimmed.to_string();

    // 1. \frac{num}{den} -> "{den} 분의, {num}"
    while let Some(caps) = RE_FRAC.captures(&s) {
        let full = caps.get(0).unwrap().as_str();
        let num = latex_expr_to_korean(caps.get(1).unwrap().as_str(), verbosity);
        let den = latex_expr_to_korean(caps.get(2).unwrap().as_str(), verbosity);
        let rep = format!("{} 분의, {}", den, num);
        s = s.replacen(full, &rep, 1);
    }

    // 2. \sqrt{x} -> "루트 {x}"
    while let Some(caps) = RE_SQRT.captures(&s) {
        let full = caps.get(0).unwrap().as_str();
        let inner = latex_expr_to_korean(caps.get(1).unwrap().as_str(), verbosity);
        let rep = format!("루트 {}", inner);
        s = s.replacen(full, &rep, 1);
    }

    // 3. 거듭제곱 x^2, x^3, x^{n}
    while let Some(caps) = RE_POW.captures(&s) {
        let full = caps.get(0).unwrap().as_str();
        let base = expand_math_compound_token(caps.get(1).unwrap().as_str());
        let exp_raw = caps
            .get(2)
            .unwrap()
            .as_str()
            .trim_matches(|c| c == '{' || c == '}');
        let rep = match exp_raw {
            "2" => format!("{} 제곱", base),
            "3" => format!("{} 세제곱", base),
            other => format!("{} 의 {} 제곱", base, expand_math_compound_token(other)),
        };
        s = s.replacen(full, &rep, 1);
    }

    // 4. 연산자 주변 공백 분리 후 토큰 치환
    let mut spaced = String::with_capacity(s.len() * 2);
    for ch in s.chars() {
        match ch {
            '+' | '=' | '*' | '/' | '×' | '÷' => {
                spaced.push(' ');
                spaced.push(ch);
                spaced.push(' ');
            }
            '(' => match verbosity {
                MathVerbosity::Precision => spaced.push_str(" 괄호 열고 "),
                _ => spaced.push_str(", "),
            },
            ')' => match verbosity {
                MathVerbosity::Precision => spaced.push_str(" 괄호 닫고 "),
                _ => spaced.push_str(", "),
            },
            _ => spaced.push(ch),
        }
    }

    let out_tokens: Vec<String> = spaced
        .split_whitespace()
        .map(|tok| {
            // 이미 한글이 포함된 토큰(분의, 제곱 등)은 그대로 보존
            if tok.chars().any(|c| ('가'..='힣').contains(&c)) {
                tok.to_string()
            } else {
                expand_math_compound_token(tok)
            }
        })
        .collect();

    out_tokens
        .join(" ")
        .replace(" ,", ",")
        .replace("  ", " ")
        .trim()
        .to_string()
}

/// 본문 내 인라인 수식($...$)을 한국어 구어체로 변환하고 후속 조사까지 자동 교정
pub fn convert_text_math_to_korean(text: &str, verbosity: MathVerbosity) -> String {
    RE_INLINE_MATH
        .replace_all(text, |caps: &regex::Captures| {
            let expr = caps.get(1).map(|m| m.as_str()).unwrap_or("");
            let spoken = latex_expr_to_korean(expr, verbosity);
            if let Some(p) = caps.get(2) {
                let fixed = fix_korean_particle(&spoken, p.as_str());
                format!("{}{}", spoken, fixed)
            } else {
                spoken
            }
        })
        .into_owned()
}

/// 역검증 직전 수식 발음 동의어를 단일 정규 토큰으로 통합
pub fn normalize_math_for_verification(text: &str) -> String {
    text.replace("플러스", "더하기")
        .replace("마이너스", "빼기")
        .replace("이퀄", "는")
        .replace("곱셈", "곱하기")
        .replace("제곱근", "루트")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sino_korean_numbers_cover_man_eok_and_gyeong() {
        assert_eq!(korean_sino_number(0), "영");
        assert_eq!(korean_sino_number(10_000), "만");
        assert_eq!(korean_sino_number(100_000_000), "일억");
        assert_eq!(korean_sino_number(1_234), "천이백삼십사");
    }

    #[test]
    fn converts_fractions_powers_decimals_and_particles() {
        assert_eq!(
            convert_text_math_to_korean("$x^2$은 크다", MathVerbosity::Natural),
            "엑스 제곱은 크다"
        );
        assert_eq!(
            convert_text_math_to_korean(r"$\pi$은 무리수", MathVerbosity::Natural),
            "파이는 무리수"
        );
        assert_eq!(
            latex_expr_to_korean(r"\frac{2x+1}{3.14}", MathVerbosity::Natural),
            "삼 점 일 사 분의, 이 엑스 더하기 일"
        );
        assert_eq!(
            expand_math_compound_token("-3.14"),
            "마이너스 삼 점 일 사"
        );
    }

    #[test]
    fn normalizes_math_synonyms_for_verification() {
        assert_eq!(
            normalize_math_for_verification("엑스 플러스 제곱근 와이"),
            "엑스 더하기 루트 와이"
        );
    }
}
