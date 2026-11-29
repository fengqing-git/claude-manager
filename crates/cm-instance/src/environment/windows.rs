use super::{Environment, script_with_locale_setter};

pub(super) fn script(environment: &Environment) -> String {
    let mut script = script_with_locale_setter(
        environment,
        r#"update-locale --locale-file /etc/locale.conf "LANG=$locale""#,
    );
    script.push_str(
        r#"if [ "$(sed -n 's/^LANG=//p' /etc/locale.conf | tr -d '"')" != "$locale" ]; then
    echo "locale verification failed" >&2
    exit 1
fi
systemctl daemon-reload
"#,
    );
    script
}

#[cfg(all(test, unix))]
mod tests;
