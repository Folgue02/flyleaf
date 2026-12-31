//! Cells copied in a spreadsheet, as they arrive on the clipboard: rows on
//! lines, with tabs between the cells.

/// The rows of a table, if this text is one. All of them are equally long.
pub fn rows(text: &str) -> Option<Vec<Vec<String>>> {
    let text = text.replace("\r\n", "\n");
    let mut rest = text.strip_suffix('\n').unwrap_or(&text);
    let mut rows = vec![Vec::new()];
    loop {
        let (cell, length) = quoted(rest).unwrap_or_else(|| {
            let length = rest.find(['\t', '\n']).unwrap_or(rest.len());
            (rest[..length].to_owned(), length)
        });
        rows.last_mut()?.push(cell.trim().to_owned());
        let after = &rest[length..];
        if after.starts_with('\n') {
            rows.push(Vec::new());
        }
        match after.get(1..) {
            Some(next) => rest = next,
            None => break,
        }
    }
    // Anything else with tabs in it, such as code, is uneven.
    let cols = rows[0].len();
    let even = cols >= 2 && rows.iter().all(|row| row.len() == cols);
    let any = rows.iter().flatten().any(|cell| !cell.is_empty());
    (even && any).then_some(rows)
}

/// A cell that had to be put in quotes because of what is in it, and how much
/// of the text it takes.
fn quoted(text: &str) -> Option<(String, usize)> {
    let inner = text.strip_prefix('"')?;
    let mut cell = String::new();
    let mut chars = inner.char_indices().peekable();
    while let Some((i, c)) = chars.next() {
        if c != '"' {
            cell.push(c);
        } else if chars.next_if(|(_, next)| *next == '"').is_some() {
            cell.push('"');
        } else {
            let end = i + 2;
            let ends = matches!(text[end..].chars().next(), None | Some('\t' | '\n'));
            // Otherwise the quotes are part of what was written.
            let needed = cell.contains(['\t', '\n', '"']);
            return (ends && needed).then_some((cell, end));
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_tables() {
        let table = |text: &str| rows(text).map(|rows| rows.iter().map(|row| row.join("|")).collect::<Vec<_>>());
        assert_eq!(table("a\tb\nc\td\n").unwrap(), ["a|b", "c|d"]);
        assert_eq!(table("a\tb\r\n\t\r\n").unwrap(), ["a|b", "|"]);
        assert_eq!(table("one\t two \tñ").unwrap(), ["one|two|ñ"]);
        assert_eq!(table("\"two\nlines\"\tb").unwrap(), ["two\nlines|b"]);
        assert_eq!(table("\"say \"\"hi\"\"\"\tb").unwrap(), ["say \"hi\"|b"]);
        assert_eq!(table("\"hi\"\t\"open").unwrap(), ["\"hi\"|\"open"]);
    }

    #[test]
    fn leaves_other_text() {
        for text in ["", "just text", "two\nlines", "fn a() {\n\tb();\n}", "\t\n\t", "a\tb\nc"] {
            assert_eq!(rows(text), None, "{text:?}");
        }
    }
}
