//! Where a password comes from when it is not stored.

use std::io::{BufRead, IsTerminal};

use anyhow::{Result, bail};

const VARIABLE: &str = "FTU_PASSWORD";

/// From standard input if asked to, else from `FTU_PASSWORD`, else typed at a prompt.
pub fn read(email: &str, from_stdin: bool) -> Result<String> {
    let password = if from_stdin {
        let mut line = String::new();
        std::io::stdin().lock().read_line(&mut line)?;
        // Spaces may be part of a password.
        line.trim_end_matches(['\r', '\n']).to_owned()
    } else if let Ok(password) = std::env::var(VARIABLE) {
        password
    } else if std::io::stdin().is_terminal() {
        rpassword::prompt_password(format!("Password for {email}: "))?
    } else {
        bail!("no password: set {VARIABLE} or use `ftu login --remember-password`");
    };
    if password.is_empty() {
        bail!("the password is empty");
    }
    Ok(password)
}
