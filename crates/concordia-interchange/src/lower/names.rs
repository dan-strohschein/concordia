//! Output file names: readable, file-system safe and unique per folder.

use concordia_import_model::unique_names;

/// `name` with anything but letters, digits, `_`, `-` and `.` replaced by `-`.
pub(crate) fn slug(name: &str) -> String {
    let s: String = name
        .chars()
        .map(
            |c| match c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') {
                true => c,
                false => '-',
            },
        )
        .collect();
    let s = s.trim_matches(|c| c == '-' || c == '.').to_owned();
    match s.is_empty() {
        true => "unnamed".to_owned(),
        false => s,
    }
}

/// Unique slugs for `names`, in order (duplicates get `-<index>`).
pub(crate) fn unique_slugs<'a>(names: impl IntoIterator<Item = &'a str>) -> Vec<String> {
    let slugs: Vec<String> = names.into_iter().map(slug).collect();
    unique_names(slugs.iter().map(|s| Some(s.as_str())))
        .into_iter()
        .map(|n| n.replace('#', "-"))
        .collect()
}

/// A relative source path is safe to mirror under the destination: `/`-separated, no `..`.
pub(crate) fn safe_relative(path: &str) -> bool {
    !path.is_empty()
        && !path.starts_with('/')
        && !path.contains('\\')
        && path
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}
