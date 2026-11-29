//! The user's home, where browsing Linux starts: the passwd database's entry for this user,
//! else `$HOME`; either only when absolute and clean.

use cm_desktop_wire::is_absolute_clean;

/// The passwd file is a few lines in our guests; more than this is not read.
const MAX_PASSWD_BYTES: u64 = 1 << 20;

pub(crate) fn user_home(uid: u32) -> Option<String> {
    use std::io::Read;
    let mut passwd = String::new();
    let from_passwd = std::fs::File::open("/etc/passwd")
        .and_then(|file| file.take(MAX_PASSWD_BYTES).read_to_string(&mut passwd))
        .ok()
        .and_then(|_| home_in_passwd(&passwd, uid));
    from_passwd
        .or_else(|| std::env::var("HOME").ok())
        .filter(|home| is_absolute_clean(home))
}

/// The home field of `uid`'s line in a passwd file.
fn home_in_passwd(passwd: &str, uid: u32) -> Option<String> {
    let uid = uid.to_string();
    passwd.lines().find_map(|line| {
        let fields: Vec<&str> = line.split(':').collect();
        (fields.len() == 7 && fields[2] == uid).then(|| fields[5].to_owned())
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const PASSWD: &str = "root:x:0:0:root:/root:/bin/bash\n\
        ann:x:1000:1000:Ann,,,:/home/ann:/bin/bash\n\
        broken:x:1001\n\
        bob:x:1002:1002::/home/bob:/bin/sh\n";

    #[test]
    fn finds_the_users_line_by_uid() {
        assert_eq!(home_in_passwd(PASSWD, 1000).as_deref(), Some("/home/ann"));
        assert_eq!(home_in_passwd(PASSWD, 0).as_deref(), Some("/root"));
        assert_eq!(home_in_passwd(PASSWD, 1002).as_deref(), Some("/home/bob"));
        assert_eq!(home_in_passwd(PASSWD, 1001), None);
        assert_eq!(home_in_passwd(PASSWD, 4242), None);
        assert_eq!(home_in_passwd("", 1000), None);
    }
}
