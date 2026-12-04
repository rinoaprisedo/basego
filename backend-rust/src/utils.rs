use std::sync::LazyLock;

use regex::Regex;

/// bcrypt's hard input limit.
pub const MAX_PASSWORD_BYTES: usize = 72;

/// 8-72 bytes, uppercase, number, symbol. Shared by auth and admin-set passwords.
pub fn validate_password_policy(password: &str) -> Result<(), &'static str> {
    if password.len() < 8 {
        return Err("password must be at least 8 characters");
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return Err("password must be at most 72 bytes");
    }
    let (mut upper, mut number, mut symbol) = (false, false, false);
    for c in password.chars() {
        if c.is_uppercase() {
            upper = true;
        } else if c.is_numeric() {
            number = true;
        } else if !c.is_alphanumeric() && !c.is_whitespace() && !c.is_control() {
            symbol = true;
        }
    }
    if !upper {
        return Err("password must contain at least one uppercase letter");
    }
    if !number {
        return Err("password must contain at least one number");
    }
    if !symbol {
        return Err("password must contain at least one symbol");
    }
    Ok(())
}

static HTML_TAG_RE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"<[^>]*>").unwrap());

/// Removes HTML tags from a string as a basic XSS guard.
pub fn strip_tags(s: &str) -> String {
    HTML_TAG_RE.replace_all(s, "").into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn password_policy() {
        let long_ok = format!("Aa1!{}", "x".repeat(68));
        let long_bad = format!("Aa1!{}", "x".repeat(69));
        let cases: Vec<(&str, &str, bool)> = vec![
            ("valid", "Passw0rd!", true),
            ("too short", "Pa1!", false),
            ("no upper", "passw0rd!", false),
            ("no digit", "Password!", false),
            ("no symbol", "Passw0rdd", false),
            ("72 bytes ok", &long_ok, true),
            ("73 bytes rejected", &long_bad, false),
        ];
        for (name, pw, ok) in cases {
            assert_eq!(validate_password_policy(pw).is_ok(), ok, "{name}");
        }
    }

    #[test]
    fn strips_tags() {
        assert_eq!(strip_tags("a<b>c</b>"), "ac");
    }
}
