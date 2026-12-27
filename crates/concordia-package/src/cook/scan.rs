//! Finding what a file or artifact names: its double-quoted string literals (RON, TOML, Rust
//! and most script languages) and the `asset:<uuid>` references inside binary artifacts.

use concordia_core::id::AssetId;

/// Longest literal treated as a possible path or reference.
const MAX_LITERAL: usize = 512;

/// The length of a UUID's text form.
const UUID_LEN: usize = 36;

/// Every double-quoted string literal in `text`, unescaped (`\"`, `\\`, `\n`, `\t`), short and
/// on one line; raw strings and comments are read like any other text.
pub(crate) fn string_literals(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '"' {
            continue;
        }
        let mut literal = String::new();
        let mut closed = false;
        while let Some(c) = chars.next() {
            match c {
                '"' => {
                    closed = true;
                    break;
                }
                '\n' => break,
                '\\' => match chars.next() {
                    Some('n') => literal.push('\n'),
                    Some('t') => literal.push('\t'),
                    Some(other) => literal.push(other),
                    None => break,
                },
                other => literal.push(other),
            }
        }
        if closed && !literal.is_empty() && literal.len() <= MAX_LITERAL {
            out.push(literal);
        }
    }
    out
}

/// The ids of every `asset:<uuid>` that appears in `bytes` (postcard keeps strings as UTF-8).
pub(crate) fn asset_ids_in(bytes: &[u8]) -> Vec<AssetId> {
    const PREFIX: &[u8] = b"asset:";
    let mut out = Vec::new();
    let mut at = 0;
    while let Some(found) = find(&bytes[at..], PREFIX) {
        let start = at + found + PREFIX.len();
        let id = bytes
            .get(start..start + UUID_LEN)
            .and_then(|b| std::str::from_utf8(b).ok())
            .and_then(|t| t.parse::<AssetId>().ok());
        out.extend(id);
        at = start;
    }
    out
}

/// Where `needle` first occurs in `hay`.
fn find(hay: &[u8], needle: &[u8]) -> Option<usize> {
    hay.windows(needle.len()).position(|w| w == needle)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn literals_are_unescaped_and_single_line() {
        let text = "a(\"one\", \"t\\\"wo\") // \"three\"\n\"unclosed\nx \"\"";
        assert_eq!(string_literals(text), ["one", "t\"wo", "three"]);
    }

    #[test]
    fn asset_ids_are_found_in_binary_bytes() {
        let id = "01a209fd-1a17-73f6-a09e-86d9b3c5812b";
        let mut bytes = vec![0u8, 7, 9];
        bytes.extend_from_slice(format!("asset:{id}#mesh/0").as_bytes());
        bytes.extend_from_slice(b"\x01asset:nope");
        let found = asset_ids_in(&bytes);
        assert_eq!(found.len(), 1);
        assert_eq!(found[0].to_string(), id);
    }
}
