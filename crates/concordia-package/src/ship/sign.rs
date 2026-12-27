//! Ad-hoc signing, which Apple silicon needs to run a program at all. Notarizing is the backlog's.

use std::path::Path;
use std::process::Command;

use crate::error::{PackageError, io};

/// Signs the bundle `app` ad hoc: no identity and no timestamp, so two signatures are equal.
pub(super) fn sign(app: &Path) -> Result<(), PackageError> {
    let program = Path::new("codesign");
    let out = Command::new(program)
        .args(["--force", "--sign", "-", "--timestamp=none"])
        .arg(app)
        .output()
        .map_err(|e| io(program, e))?;
    match out.status.success() {
        true => Ok(()),
        false => Err(PackageError::Bundle(format!(
            "codesign {}: {}",
            app.display(),
            String::from_utf8_lossy(&out.stderr).trim()
        ))),
    }
}
