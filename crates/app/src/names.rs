//! Telling when two names are really one: "NieR:Automata", "Nier Automata"
//! and "nier-automata" are the same name, and "Konata Izumi" and
//! "Konata Izmui" probably are.

/// What spellings of one name have in common: lowercase letters and digits
/// only, with accents and long-vowel marks dropped ("Kyōko" is "kyoko").
pub fn loose_key(name: &str) -> String {
    let key: String = name
        .chars()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .map(plain_letter)
        .collect();
    if key.is_empty() {
        // A name of only symbols, such as ":)", is only the same as itself.
        name.trim().to_lowercase()
    } else {
        key
    }
}

fn plain_letter(c: char) -> char {
    match c {
        'à' | 'á' | 'â' | 'ã' | 'ä' | 'å' | 'ā' => 'a',
        'ç' => 'c',
        'è' | 'é' | 'ê' | 'ë' | 'ē' => 'e',
        'ì' | 'í' | 'î' | 'ï' | 'ī' => 'i',
        'ñ' => 'n',
        'ò' | 'ó' | 'ô' | 'õ' | 'ö' | 'ø' | 'ō' => 'o',
        'ù' | 'ú' | 'û' | 'ü' | 'ū' => 'u',
        'ý' | 'ÿ' => 'y',
        c => c,
    }
}

/// Whether two loose keys are probably the same name: equal, or a typo
/// apart (a letter wrong, missing, extra or two swapped; up to two in long
/// names). Short names must be equal, so "cat" and "hat" stay apart, and so
/// must their numbers, so "part1" and "part2" do too.
pub fn similar(a: &str, b: &str) -> bool {
    if a == b {
        return true;
    }
    let digits = |s: &str| s.chars().filter(char::is_ascii_digit).collect::<String>();
    if digits(a) != digits(b) {
        return false;
    }
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let shorter = a.len().min(b.len());
    let allowed = match shorter {
        0..5 => return false,
        5..10 => 1,
        _ => 2,
    };
    a.len().abs_diff(b.len()) <= allowed && typos(&a, &b) <= allowed
}

/// Letters wrong, missing, extra or swapped between `a` and `b`.
fn typos(a: &[char], b: &[char]) -> usize {
    // d[i][j]: typos between a[..i] and b[..j].
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            let mut best = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                best = best.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = best;
        }
    }
    d[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spellings_of_one_name_share_a_key() {
        let key = loose_key("NieR:Automata");
        assert_eq!(key, "nierautomata");
        for other in ["Nier Automata", "nier-automata", "NIER_AUTOMATA "] {
            assert_eq!(loose_key(other), key);
        }
        assert_eq!(loose_key("Kyōko"), loose_key("Kyoko"));
        assert_eq!(loose_key("Pokémon"), "pokemon");
        assert_eq!(loose_key("泉こなた"), "泉こなた");
        assert_eq!(loose_key(":)"), ":)");
    }

    #[test]
    fn typos_are_similar_but_different_names_are_not() {
        let s = |a: &str, b: &str| similar(&loose_key(a), &loose_key(b));
        assert!(s("Konata Izumi", "Konata Izmui"));
        assert!(s("Nier Automata", "NieR Autmata"));
        assert!(s("Blue eyes", "Blue eye"));
        assert!(!s("Cat", "Hat"));
        assert!(!s("Season 1", "Season 2"));
        assert!(!s("Blonde hair", "Blue hair"));
        assert!(!s("Kagami", "Tsukasa"));
    }
}
