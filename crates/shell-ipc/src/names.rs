/// Stable path prefix for this phase's shell control pipe.
///
/// This is deliberately scoped to the B5 slice rather than claiming the final
/// `mako-*` namespace, which is owned by the shared IPC/shell design.
pub const PIPE_PREFIX: &str = "mako-shell-b5";

/// Build a name safe for `interprocess::local_socket` namespaced names.
pub fn pipe_name_for(user: &str) -> String {
    let mut clean = String::new();
    for ch in user.chars() {
        if ch.is_ascii_alphanumeric() || ch == '-' || ch == '_' {
            clean.push(ch);
        } else {
            clean.push('_');
        }
    }
    if clean.is_empty() {
        clean.push_str("user");
    }
    format!("{PIPE_PREFIX}-{clean}")
}

/// Name for the current user. The client and server must resolve the same user.
pub fn default_pipe_name() -> String {
    let user = std::env::var("USERNAME")
        .or_else(|_| std::env::var("USER"))
        .unwrap_or_else(|_| "user".to_owned());
    pipe_name_for(&user)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn user_names_are_normalised_and_bounded_to_characters_pipes_accept() {
        assert_eq!(pipe_name_for("Ana"), "mako-shell-b5-Ana");
        assert_eq!(pipe_name_for("DOMAIN\\user"), "mako-shell-b5-DOMAIN_user");
        assert_eq!(pipe_name_for(" a b "), "mako-shell-b5-_a_b_");
        assert!(!pipe_name_for("").is_empty());
    }
}
