//! Generic diagnostic filtering, matching the compatibility console's text rules.
//! Apply only to diagnostic copies; executable inputs and captured raw bytes stay exact.
use std::sync::LazyLock;
pub(crate) fn redact(text: &str) -> String {
    static BEARER: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r"(?i)(bearer\s+)[A-Za-z0-9._~+/=-]+").unwrap());
    static KEY_VALUE: LazyLock<regex::Regex> = LazyLock::new(|| {
        regex::Regex::new(r#"(?i)((?:api[_-]?key|password|secret|access[_-]?token)["']?\s*[=:]\s*["']?)[^\s"',;}]+"#).unwrap()
    });
    static URL_CREDENTIAL: LazyLock<regex::Regex> =
        LazyLock::new(|| regex::Regex::new(r#"(?i)((?:https?|socks5h?)://)[^/?#\s"']+@"#).unwrap());
    let text = BEARER.replace_all(text, "${1}[REDACTED]");
    let text = KEY_VALUE.replace_all(&text, "${1}[REDACTED]");
    URL_CREDENTIAL
        .replace_all(&text, "${1}[REDACTED]@")
        .into_owned()
}
#[cfg(test)]
mod tests {
    #[test]
    fn direct_roles_without_an_explicit_key_receive_the_generic_diagnostic_filter() {
        let scope = crate::execution::ScopedEnvironment::default();
        let text =
            "Bearer synthetic-role-token https://user:synthetic-role-password@host.example/path";
        let result = scope.redact(text);
        assert!(!result.contains("synthetic-role"));
        assert!(result.contains("host.example/path"));
    }
}
