//! The notices file: an index of components, then each distinct licence text once.

use std::collections::BTreeMap;
use std::fmt::Write as _;

use super::collect::Component;

/// The first line, which marks a file as notices.
const TITLE: &str = "THIRD-PARTY NOTICES";

const RULE: &str =
    "--------------------------------------------------------------------------------";

/// Whether `text` is a notices file this module wrote.
pub(super) fn is_notices(text: &str) -> bool {
    text.starts_with(TITLE)
}

/// `components` sorted by name, each naming its texts by number.
pub(super) fn render(mut components: Vec<Component>) -> String {
    components.sort_by_cached_key(|c| (c.name.to_lowercase(), c.version.clone()));
    let mut numbers: BTreeMap<&str, usize> = BTreeMap::new();
    let mut texts: Vec<&str> = Vec::new();
    let mut out = format!(
        "{TITLE}\n\nThis program is built with the software listed here. Each entry gives its \
         licence and the\nnumbers of its licence texts, which follow the list.\n\n"
    );
    for c in &components {
        let refs: Vec<String> = c
            .texts
            .iter()
            .map(|t| {
                let number = *numbers.entry(&t.body).or_insert_with(|| {
                    texts.push(&t.body);
                    texts.len()
                });
                format!("[{number}] {}", t.file)
            })
            .collect();
        let _ = writeln!(out, "{}", format!("{} {}", c.name, c.version).trim_end());
        let _ = writeln!(out, "    Licence: {}", c.license);
        if let Some(url) = &c.url {
            let _ = writeln!(out, "    Source:  {url}");
        }
        let _ = writeln!(out, "    Texts:   {}", refs.join(", "));
    }
    for (i, text) in texts.iter().enumerate() {
        let _ = write!(out, "\n{RULE}\n[{}]\n{RULE}\n\n{text}\n", i + 1);
    }
    out
}
