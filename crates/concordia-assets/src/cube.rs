//! The `.cube` 3D LUT text format (Adobe Cube LUT 1.0, plus Resolve's `LUT_3D_INPUT_RANGE`):
//! keywords, then `size`³ rows of three values, red varying fastest. 1D LUTs are refused.

use crate::lut::{LUT_SIZES, LutData, LutError};

/// Why a `.cube` file was refused; every error but [`CubeError::NoSize`] names its 1-based line.
#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum CubeError {
    /// A line is malformed or out of place.
    #[error("line {line}: {reason}")]
    Line {
        /// The 1-based line.
        line: usize,
        /// What is wrong with it.
        reason: String,
    },
    /// The file is a 1D LUT (or has a 1D shaper), which Concordia doesn't import.
    #[error(
        "line {line}: {keyword} makes this a 1D LUT (or a 1D shaper); only 3D LUTs are \
         imported: export it as a 3D LUT with LUT_3D_SIZE"
    )]
    OneDimensional {
        /// The 1-based line.
        line: usize,
        /// The 1D keyword found.
        keyword: String,
    },
    /// The file never gives `LUT_3D_SIZE`.
    #[error("no LUT_3D_SIZE: a .cube 3D LUT must give its size before the table")]
    NoSize,
}

impl CubeError {
    /// The 1-based line the error is on, if it is on one.
    pub fn line(&self) -> Option<usize> {
        match self {
            Self::Line { line, .. } | Self::OneDimensional { line, .. } => Some(*line),
            Self::NoSize => None,
        }
    }
}

/// Parses `.cube` text into a validated [`LutData`] (its `TITLE` kept).
pub fn parse_cube(text: &str) -> Result<LutData, CubeError> {
    let mut parser = Parser::default();
    for (index, raw) in text.lines().enumerate() {
        parser.line = index + 1;
        parser.feed(raw.trim())?;
    }
    parser.finish()
}

/// The parse state: the header seen so far, then the table.
#[derive(Default)]
struct Parser {
    line: usize,
    title: Option<String>,
    size: Option<u32>,
    domain_min: Option<([f32; 3], usize)>,
    domain_max: Option<([f32; 3], usize)>,
    rows: Vec<[f32; 3]>,
}

impl Parser {
    fn error(&self, reason: impl Into<String>) -> CubeError {
        CubeError::Line {
            line: self.line,
            reason: reason.into(),
        }
    }

    /// One trimmed line: blank, comment, keyword or table row.
    fn feed(&mut self, line: &str) -> Result<(), CubeError> {
        if line.is_empty() || line.starts_with('#') {
            return Ok(());
        }
        let starts_numeric = line
            .chars()
            .next()
            .is_some_and(|c| c.is_ascii_digit() || matches!(c, '-' | '+' | '.'));
        let (keyword, rest) = line.split_once(char::is_whitespace).unwrap_or((line, ""));
        match starts_numeric || is_float_word(keyword) {
            true => self.row(line),
            false => self.keyword(keyword, rest.trim()),
        }
    }

    fn keyword(&mut self, keyword: &str, rest: &str) -> Result<(), CubeError> {
        if keyword.starts_with("LUT_1D_") {
            return Err(CubeError::OneDimensional {
                line: self.line,
                keyword: keyword.to_owned(),
            });
        }
        if !self.rows.is_empty() {
            return Err(self.error(format!(
                "{keyword} after the table started; keywords come before the table"
            )));
        }
        match keyword {
            "TITLE" => self.title = Some(self.title_of(rest)?),
            "LUT_3D_SIZE" => self.size = Some(self.size_of(rest)?),
            "DOMAIN_MIN" => self.domain_min = Some((self.triple(keyword, rest)?, self.line)),
            "DOMAIN_MAX" => self.domain_max = Some((self.triple(keyword, rest)?, self.line)),
            "LUT_3D_INPUT_RANGE" => {
                let [min, max] = self.numbers::<2>(keyword, rest)?;
                self.domain_min = Some(([min; 3], self.line));
                self.domain_max = Some(([max; 3], self.line));
            }
            other => {
                return Err(self.error(format!(
                    "unknown keyword {other:?}; expected TITLE, LUT_3D_SIZE, DOMAIN_MIN, \
                     DOMAIN_MAX or LUT_3D_INPUT_RANGE"
                )));
            }
        }
        Ok(())
    }

    fn title_of(&self, rest: &str) -> Result<String, CubeError> {
        let inner = rest.strip_prefix('"').and_then(|r| r.strip_suffix('"'));
        inner
            .map(str::to_owned)
            .ok_or_else(|| self.error(format!("TITLE needs a quoted string, got {rest:?}")))
    }

    fn size_of(&self, rest: &str) -> Result<u32, CubeError> {
        if self.size.is_some() {
            return Err(self.error("LUT_3D_SIZE given twice"));
        }
        let bad = || {
            self.error(format!(
                "LUT_3D_SIZE must be one whole number in 2..=64, got {rest:?}"
            ))
        };
        let size: u32 = rest.parse().map_err(|_| bad())?;
        match LUT_SIZES.contains(&size) {
            true => Ok(size),
            false => Err(bad()),
        }
    }

    fn triple(&self, keyword: &str, rest: &str) -> Result<[f32; 3], CubeError> {
        self.numbers::<3>(keyword, rest)
    }

    /// Exactly `N` finite numbers, each within f16's range.
    fn numbers<const N: usize>(&self, what: &str, rest: &str) -> Result<[f32; N], CubeError> {
        let words: Vec<&str> = rest.split_whitespace().collect();
        if words.len() != N {
            return Err(self.error(format!(
                "{what} needs {N} values, got {}: {rest:?}",
                words.len()
            )));
        }
        let mut out = [0.0; N];
        for (slot, word) in out.iter_mut().zip(&words) {
            let value: f32 = word
                .parse()
                .map_err(|_| self.error(format!("{word:?} is not a number")))?;
            if !value.is_finite() || value.abs() > f32::from(half::f16::MAX) {
                return Err(self.error(format!(
                    "{word:?}: values must be finite and within ±65504 (f16)"
                )));
            }
            *slot = value;
        }
        Ok(out)
    }

    fn row(&mut self, line: &str) -> Result<(), CubeError> {
        let Some(size) = self.size else {
            return Err(self.error("a table row before LUT_3D_SIZE; give the size first"));
        };
        let expected = (size as usize).pow(3);
        if self.rows.len() == expected {
            return Err(self.error(format!(
                "more than the {expected} entries LUT_3D_SIZE {size} needs"
            )));
        }
        let row = self.numbers::<3>("a table row", line)?;
        self.rows.push(row);
        Ok(())
    }

    fn finish(self) -> Result<LutData, CubeError> {
        let size = self.size.ok_or(CubeError::NoSize)?;
        let expected = (size as usize).pow(3);
        if self.rows.len() != expected {
            return Err(self.error(format!(
                "the table ends after {} of the {expected} entries LUT_3D_SIZE {size} needs",
                self.rows.len()
            )));
        }
        let (min, min_line) = self.domain_min.unwrap_or(([0.0; 3], 0));
        let (max, max_line) = self.domain_max.unwrap_or(([1.0; 3], 0));
        let lut = LutData::new(size, min, max, &self.rows).map_err(|e| match e {
            LutError::Domain { .. } => CubeError::Line {
                line: min_line.max(max_line).max(1),
                reason: format!("DOMAIN_MIN must be below DOMAIN_MAX on every channel: {e}"),
            },
            other => self.error(other.to_string()),
        })?;
        Ok(lut.with_title(self.title))
    }
}

/// `nan`, `inf` and friends, which `f32::from_str` accepts: rows, so they fail as non-finite.
fn is_float_word(word: &str) -> bool {
    let lower = word.to_ascii_lowercase();
    matches!(
        lower.trim_start_matches(['+', '-']),
        "nan" | "inf" | "infinity"
    )
}
