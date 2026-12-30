//! Fuzzy matching for the finder: the letters of each word have to appear in
//! order, but not next to each other. "logpg" finds "Login page".

/// The letter to compare: lower case and without accents, one for one so that
/// positions stay the same.
fn fold(c: char) -> char {
    let c = c.to_lowercase().next().unwrap_or(c);
    match c {
        'á' | 'à' | 'â' | 'ä' | 'ã' | 'å' => 'a',
        'é' | 'è' | 'ê' | 'ë' => 'e',
        'í' | 'ì' | 'î' | 'ï' => 'i',
        'ó' | 'ò' | 'ô' | 'ö' | 'õ' => 'o',
        'ú' | 'ù' | 'û' | 'ü' => 'u',
        'ñ' => 'n',
        'ç' => 'c',
        _ => c,
    }
}

/// How well `query` fits `text`, and which characters it matched. `None` when
/// it does not. Its words can come in any order. `name_at` is the character
/// where the name itself starts, after the sections it is in.
pub fn find(query: &str, text: &str, name_at: usize) -> Option<(i32, Vec<usize>)> {
    let chars: Vec<char> = text.chars().collect();
    let folded: Vec<char> = chars.iter().copied().map(fold).collect();
    // What it is worth to match each character by itself.
    let worth: Vec<i32> = (0..chars.len())
        .map(|j| {
            let before = j.checked_sub(1).map(|b| chars[b]);
            let starts_word = before.is_none_or(|b| !b.is_alphanumeric() || (b.is_lowercase() && chars[j].is_uppercase()));
            1 + if starts_word { 8 } else { 0 } + if j >= name_at { 2 } else { 0 }
        })
        .collect();

    let mut total = 0;
    let mut matched = Vec::new();
    for word in query.split(|c: char| c.is_whitespace() || c == '/').filter(|word| !word.is_empty()) {
        let word: Vec<char> = word.chars().map(fold).collect();
        let (score, places) = find_word(&word, &folded, &worth)?;
        total += score;
        matched.extend(places);
    }
    matched.sort_unstable();
    matched.dedup();
    // Among equals, the one with less that was not asked for.
    Some((total * 8 - chars.len() as i32, matched))
}

/// The best way to find `word`, letter by letter.
fn find_word(word: &[char], text: &[char], worth: &[i32]) -> Option<(i32, Vec<usize>)> {
    const TOGETHER: i32 = 6;
    const GAP: i32 = 2;
    // For the letters so far: the best score ending at each character, and
    // where the letter before was found.
    let mut best: Vec<Option<i32>> = Vec::new();
    let mut from: Vec<Vec<usize>> = Vec::new();
    for (i, letter) in word.iter().enumerate() {
        let mut row = vec![None; text.len()];
        let mut came = vec![0; text.len()];
        // The best earlier place that is not directly before this one; it
        // loses worth with every character skipped.
        let mut apart: Option<(i32, usize)> = None;
        for j in 0..text.len() {
            if i > 0 && j >= 2 {
                let faded = apart.map(|(score, at)| (score - 1, at));
                let nearer = best[j - 2].map(|score| (score - GAP, j - 2));
                apart = faded.max(nearer);
            }
            if text[j] != *letter {
                continue;
            }
            if i == 0 {
                row[j] = Some(worth[j]);
                continue;
            }
            let together = j.checked_sub(1).and_then(|b| best[b].map(|score| (score + TOGETHER, b)));
            if let Some((score, at)) = together.max(apart) {
                row[j] = Some(score + worth[j]);
                came[j] = at;
            }
        }
        best = row;
        from.push(came);
    }
    let (score, mut at) = best.iter().enumerate().filter_map(|(j, score)| Some(((*score)?, j))).max_by_key(|(score, j)| (*score, usize::MAX - j))?;
    let mut places = vec![at];
    for came in from.iter().skip(1).rev() {
        at = came[at];
        places.push(at);
    }
    Some((score, places))
}

#[cfg(test)]
mod tests {
    use super::find;

    /// The names in the order the finder lists them.
    fn ranked<'a>(query: &str, names: &[&'a str]) -> Vec<&'a str> {
        let mut found: Vec<_> = names
            .iter()
            .filter_map(|name| {
                let name_at = name.rfind('/').map_or(0, |at| name[..=at].chars().count());
                Some((find(query, name, name_at)?.0, *name))
            })
            .collect();
        found.sort_by_key(|(score, _)| -score);
        found.into_iter().map(|(_, name)| name).collect()
    }

    #[test]
    fn letters_in_order() {
        assert_eq!(ranked("lgn", &["App/Login", "App/Angle"]), ["App/Login"]);
        assert_eq!(find("log", "App/Login", 4).unwrap().1, [4, 5, 6]);
        assert!(find("x", "", 0).is_none());
    }

    #[test]
    fn sections_count_too() {
        let names = ["Design/Login", "Notes/Design ideas", "Design/Colours"];
        assert_eq!(ranked("design", &names)[0], "Notes/Design ideas");
        assert_eq!(ranked("design", &names).len(), 3);
        assert_eq!(ranked("login des", &names), ["Design/Login"]);
        assert_eq!(ranked("des/col", &names), ["Design/Colours"]);
    }

    #[test]
    fn word_starts_and_accents() {
        assert_eq!(ranked("np", &["Snippets", "New page"])[0], "New page");
        assert_eq!(ranked("seccion", &["Nueva sección"]).len(), 1);
    }
}
