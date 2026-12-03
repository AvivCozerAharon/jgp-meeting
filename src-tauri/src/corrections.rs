//! Correções automáticas da transcrição: regras "errado -> certo" das Configurações,
//! aplicadas como palavra inteira, sem diferenciar maiúsculas (ex.: "fidique -> FIDC").

/// Uma regra por linha: `errado -> certo` (aceita também `=>` e `→`).
pub fn parse(rules: &str) -> Vec<(String, String)> {
    rules
        .lines()
        .filter_map(|line| {
            let (from, to) = ["->", "=>", "→"].iter().find_map(|sep| line.split_once(sep))?;
            let (from, to) = (from.trim(), to.trim());
            (!from.is_empty()).then(|| (from.to_string(), to.to_string()))
        })
        .collect()
}

/// Aplica todas as regras ao texto.
pub fn apply(text: &str, rules: &[(String, String)]) -> String {
    let mut out = text.to_string();
    for (from, to) in rules {
        out = replace_word(&out, from, to).0;
    }
    out
}

fn same_char(a: char, b: char) -> bool {
    a == b || a.to_lowercase().eq(b.to_lowercase())
}

/// Troca `from` por `to` quando aparece como palavra inteira (sem letra/dígito colado
/// antes ou depois), sem diferenciar maiúsculas. Devolve o texto e quantas trocas fez.
pub fn replace_word(text: &str, from: &str, to: &str) -> (String, usize) {
    let chars: Vec<char> = text.chars().collect();
    let pat: Vec<char> = from.chars().collect();
    if pat.is_empty() || pat.len() > chars.len() {
        return (text.to_string(), 0);
    }
    let mut out = String::with_capacity(text.len());
    let mut count = 0;
    let mut i = 0;
    while i < chars.len() {
        let fits = i + pat.len() <= chars.len()
            && (i == 0 || !chars[i - 1].is_alphanumeric())
            && chars.get(i + pat.len()).map_or(true, |c| !c.is_alphanumeric())
            && pat.iter().enumerate().all(|(k, p)| same_char(chars[i + k], *p));
        if fits {
            out.push_str(to);
            count += 1;
            i += pat.len();
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    (out, count)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_rules() {
        let r = parse("fidique -> FIDC\nregia => Régia\n\nsem seta\n  vorcaro → Vorcaro ");
        assert_eq!(r, vec![
            ("fidique".into(), "FIDC".into()),
            ("regia".into(), "Régia".into()),
            ("vorcaro".into(), "Vorcaro".into()),
        ]);
    }

    #[test]
    fn whole_word_case_insensitive() {
        let (t, n) = replace_word("Caso um fidique, o Fidique e fidiques", "fidique", "FIDC");
        assert_eq!(t, "Caso um FIDC, o FIDC e fidiques");
        assert_eq!(n, 2);
        // não troca dentro de outra palavra
        assert_eq!(replace_word("alinhamento ali", "ali", "lá").0, "alinhamento lá");
        // acentos contam como letra
        assert_eq!(replace_word("régia regia", "regia", "Régia").0, "régia Régia");
    }

    #[test]
    fn multi_word() {
        assert_eq!(apply("a jota gê pê falou", &parse("jota gê pê -> JGP")), "a JGP falou");
    }
}
