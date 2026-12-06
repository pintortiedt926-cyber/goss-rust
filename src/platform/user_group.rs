use crate::platform::{GroupProvider, SysResult, UserProvider};

pub struct DefUser {
    username: String,
}

impl DefUser {
    pub fn new(username: &str) -> Self {
        Self {
            username: username.to_string(),
        }
    }
}

pub struct DefGroup {
    groupname: String,
}

impl DefGroup {
    pub fn new(groupname: &str) -> Self {
        Self {
            groupname: groupname.to_string(),
        }
    }
}

/// Parses `/etc/group` entries matching upstream `system/user_group_unix.go:groupsForUser`.
pub fn parse_groups_for_user(username: &str, pgid: i64, content: &str) -> Vec<String> {
    let mut out = Vec::new();
    for line in content.lines() {
        if line.is_empty() {
            continue;
        }
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() != 4 {
            continue;
        }
        if let Ok(gid) = parts[2].parse::<i64>()
            && gid == pgid
        {
            out.push(parts[0].to_string());
            continue;
        }
        for member in parts[3].split(',') {
            if member == username {
                out.push(parts[0].to_string());
            }
        }
    }
    out.sort();
    out
}

/// Parses `/etc/passwd` to locate a user's login shell matching upstream `system/user_unix.go`.
pub fn parse_shell_from_passwd(username: &str, content: &str) -> SysResult<String> {
    for line in content.lines() {
        let parts: Vec<&str> = line.split(':').collect();
        if parts.len() != 7 {
            return Err("invalid entry in /etc/passwd".into());
        }
        if parts[0] == username {
            return Ok(parts[6].to_string());
        }
    }
    Err(format!("unknown user {username}"))
}

#[cfg(unix)]
mod unix_impl {
    use std::ffi::{CStr, CString};
    use std::ptr;
    use std::time::Duration;

    use crate::platform::SysResult;
    use crate::platform::exec::run_program;

    pub struct PasswdEntry {
        pub name: String,
        pub uid: u32,
        pub gid: u32,
        pub home: String,
        pub shell: String,
    }

    pub struct GroupEntry {
        pub name: String,
        pub gid: u32,
    }

    pub fn lookup_user_by_name(username: &str) -> SysResult<PasswdEntry> {
        let cname =
            CString::new(username).map_err(|_| format!("invalid username: {username:?}"))?;
        let mut pwd = std::mem::MaybeUninit::<libc::passwd>::zeroed();
        let mut buf_size = 4096usize;
        loop {
            let mut buf = vec![0u8; buf_size];
            let mut result: *mut libc::passwd = ptr::null_mut();
            // SAFETY: Buffers are validly allocated for the duration of `getpwnam_r`.
            let rc = unsafe {
                libc::getpwnam_r(
                    cname.as_ptr(),
                    pwd.as_mut_ptr(),
                    buf.as_mut_ptr().cast::<libc::c_char>(),
                    buf.len(),
                    &mut result,
                )
            };
            if rc == libc::ERANGE && buf_size < 1024 * 1024 {
                buf_size *= 2;
                continue;
            }
            if rc != 0 {
                return Err(format!("user lookup failed for {username}: errno {rc}"));
            }
            if result.is_null() {
                return Err(format!("user: unknown user {username}"));
            }
            // SAFETY: `result` is non-null, pointing to initialized `pwd` backed by `buf`.
            let p = unsafe { &*result };
            return Ok(passwd_to_entry(p));
        }
    }

    pub fn lookup_user_by_uid(uid: u32) -> SysResult<PasswdEntry> {
        let mut pwd = std::mem::MaybeUninit::<libc::passwd>::zeroed();
        let mut buf_size = 4096usize;
        loop {
            let mut buf = vec![0u8; buf_size];
            let mut result: *mut libc::passwd = ptr::null_mut();
            // SAFETY: Buffers are validly allocated for the duration of `getpwuid_r`.
            let rc = unsafe {
                libc::getpwuid_r(
                    uid as libc::uid_t,
                    pwd.as_mut_ptr(),
                    buf.as_mut_ptr().cast::<libc::c_char>(),
                    buf.len(),
                    &mut result,
                )
            };
            if rc == libc::ERANGE && buf_size < 1024 * 1024 {
                buf_size *= 2;
                continue;
            }
            if rc != 0 || result.is_null() {
                return Err(format!("user: unknown userid {uid}"));
            }
            // SAFETY: `result` is non-null, backed by `buf`.
            let p = unsafe { &*result };
            return Ok(passwd_to_entry(p));
        }
    }

    pub fn lookup_group_by_name(groupname: &str) -> SysResult<GroupEntry> {
        let cname =
            CString::new(groupname).map_err(|_| format!("invalid groupname: {groupname:?}"))?;
        let mut grp = std::mem::MaybeUninit::<libc::group>::zeroed();
        let mut buf_size = 4096usize;
        loop {
            let mut buf = vec![0u8; buf_size];
            let mut result: *mut libc::group = ptr::null_mut();
            // SAFETY: Buffers are validly allocated for the duration of `getgrnam_r`.
            let rc = unsafe {
                libc::getgrnam_r(
                    cname.as_ptr(),
                    grp.as_mut_ptr(),
                    buf.as_mut_ptr().cast::<libc::c_char>(),
                    buf.len(),
                    &mut result,
                )
            };
            if rc == libc::ERANGE && buf_size < 1024 * 1024 {
                buf_size *= 2;
                continue;
            }
            if rc != 0 {
                return Err(format!("group lookup failed for {groupname}: errno {rc}"));
            }
            if result.is_null() {
                return Err(format!("group: unknown group {groupname}"));
            }
            // SAFETY: `result` is non-null, backed by `buf`.
            let g = unsafe { &*result };
            return Ok(GroupEntry {
                name: cstr_lossy(g.gr_name),
                gid: g.gr_gid,
            });
        }
    }

    pub fn lookup_group_by_gid(gid: u32) -> SysResult<GroupEntry> {
        let mut grp = std::mem::MaybeUninit::<libc::group>::zeroed();
        let mut buf_size = 4096usize;
        loop {
            let mut buf = vec![0u8; buf_size];
            let mut result: *mut libc::group = ptr::null_mut();
            // SAFETY: Buffers are validly allocated for the duration of `getgrgid_r`.
            let rc = unsafe {
                libc::getgrgid_r(
                    gid as libc::gid_t,
                    grp.as_mut_ptr(),
                    buf.as_mut_ptr().cast::<libc::c_char>(),
                    buf.len(),
                    &mut result,
                )
            };
            if rc == libc::ERANGE && buf_size < 1024 * 1024 {
                buf_size *= 2;
                continue;
            }
            if rc != 0 || result.is_null() {
                return Err(format!("group: unknown groupid {gid}"));
            }
            // SAFETY: `result` is non-null, backed by `buf`.
            let g = unsafe { &*result };
            return Ok(GroupEntry {
                name: cstr_lossy(g.gr_name),
                gid: g.gr_gid,
            });
        }
    }

    pub fn lookup_username_with_getent(uid: u32, timeout_ms: u64) -> SysResult<String> {
        if let Ok(entry) = lookup_user_by_uid(uid) {
            return Ok(entry.name);
        }
        let uid_s = uid.to_string();
        let out = run_program(
            "getent",
            &["passwd", &uid_s],
            Duration::from_millis(timeout_ms),
            65_536,
        )
        .map_err(|e| format!("Error: no matching entries in passwd file. getent passwd: {e}"))?;
        if out.status != 0 {
            return Err(format!(
                "Error: no matching entries in passwd file. getent passwd: exit status {}",
                out.status
            ));
        }
        let line = String::from_utf8_lossy(&out.stdout);
        Ok(line.split(':').next().unwrap_or("").to_string())
    }

    pub fn lookup_groupname_with_getent(gid: u32, timeout_ms: u64) -> SysResult<String> {
        if let Ok(entry) = lookup_group_by_gid(gid) {
            return Ok(entry.name);
        }
        let gid_s = gid.to_string();
        let out = run_program(
            "getent",
            &["group", &gid_s],
            Duration::from_millis(timeout_ms),
            65_536,
        )
        .map_err(|e| format!("Error: no matching entries in passwd file. getent group: {e}"))?;
        if out.status != 0 {
            return Err(format!(
                "Error: no matching entries in passwd file. getent group: exit status {}",
                out.status
            ));
        }
        let line = String::from_utf8_lossy(&out.stdout);
        Ok(line.split(':').next().unwrap_or("").to_string())
    }

    fn passwd_to_entry(p: &libc::passwd) -> PasswdEntry {
        PasswdEntry {
            name: cstr_lossy(p.pw_name),
            uid: p.pw_uid,
            gid: p.pw_gid,
            home: cstr_lossy(p.pw_dir),
            shell: cstr_lossy(p.pw_shell),
        }
    }

    fn cstr_lossy(ptr: *const libc::c_char) -> String {
        if ptr.is_null() {
            String::new()
        } else {
            // SAFETY: Non-null NUL-terminated string returned inside caller-owned `get*_r` buffer.
            unsafe { CStr::from_ptr(ptr) }
                .to_string_lossy()
                .into_owned()
        }
    }

    pub fn current_uid() -> u32 {
        // SAFETY: `getuid()` has no preconditions and never fails.
        unsafe { libc::getuid() }
    }
}

#[cfg(unix)]
pub fn lookup_username_by_uid(uid: u32, timeout_ms: u64) -> SysResult<String> {
    unix_impl::lookup_username_with_getent(uid, timeout_ms)
}

#[cfg(unix)]
pub fn lookup_groupname_by_gid(gid: u32, timeout_ms: u64) -> SysResult<String> {
    unix_impl::lookup_groupname_with_getent(gid, timeout_ms)
}

pub fn current_user_home() -> SysResult<String> {
    #[cfg(unix)]
    {
        if let Ok(entry) = unix_impl::lookup_user_by_uid(unix_impl::current_uid())
            && !entry.home.is_empty()
        {
            return Ok(entry.home);
        }
        std::env::var("HOME").map_err(|_| "cannot determine current user home directory".into())
    }
    #[cfg(windows)]
    {
        std::env::var("USERPROFILE")
            .or_else(|_| std::env::var("HOME"))
            .map_err(|_| "cannot determine current user home directory".into())
    }
}

pub fn lookup_user_home(username: &str) -> SysResult<String> {
    #[cfg(unix)]
    {
        Ok(unix_impl::lookup_user_by_name(username)?.home)
    }
    #[cfg(not(unix))]
    {
        Err(format!(
            "user home lookup for {username:?} is not supported on this platform"
        ))
    }
}

#[cfg(unix)]
impl UserProvider for DefUser {
    fn username(&self) -> String {
        self.username.clone()
    }

    fn exists(&self) -> SysResult<bool> {
        Ok(unix_impl::lookup_user_by_name(&self.username).is_ok())
    }

    fn uid(&self) -> SysResult<i64> {
        Ok(i64::from(
            unix_impl::lookup_user_by_name(&self.username)?.uid,
        ))
    }

    fn gid(&self) -> SysResult<i64> {
        Ok(i64::from(
            unix_impl::lookup_user_by_name(&self.username)?.gid,
        ))
    }

    fn groups(&self) -> SysResult<Vec<String>> {
        let content =
            std::fs::read_to_string("/etc/group").map_err(|e| format!("open /etc/group: {e}"))?;
        let pgid = self.gid()?;
        Ok(parse_groups_for_user(&self.username, pgid, &content))
    }

    fn home(&self) -> SysResult<String> {
        Ok(unix_impl::lookup_user_by_name(&self.username)?.home)
    }

    fn shell(&self) -> SysResult<String> {
        let content =
            std::fs::read_to_string("/etc/passwd").map_err(|e| format!("open /etc/passwd: {e}"))?;
        match parse_shell_from_passwd(&self.username, &content) {
            Ok(sh) => Ok(sh),
            Err(e) => {
                // Fall back to NSS `pw_shell` when user comes from LDAP/SSSD rather than /etc/passwd.
                if let Ok(entry) = unix_impl::lookup_user_by_name(&self.username)
                    && !entry.shell.is_empty()
                {
                    return Ok(entry.shell);
                }
                Err(e)
            }
        }
    }
}

#[cfg(not(unix))]
impl UserProvider for DefUser {
    fn username(&self) -> String {
        self.username.clone()
    }

    fn exists(&self) -> SysResult<bool> {
        Err("user resource is not supported on this platform".into())
    }

    fn uid(&self) -> SysResult<i64> {
        Err("user.uid is not supported on this platform".into())
    }

    fn gid(&self) -> SysResult<i64> {
        Err("user.gid is not supported on this platform".into())
    }

    fn groups(&self) -> SysResult<Vec<String>> {
        Err("user.groups is not supported on this platform".into())
    }

    fn home(&self) -> SysResult<String> {
        Err("user.home is not supported on this platform".into())
    }

    fn shell(&self) -> SysResult<String> {
        Err("unsupported operating system".into())
    }
}

#[cfg(unix)]
impl GroupProvider for DefGroup {
    fn groupname(&self) -> String {
        self.groupname.clone()
    }

    fn exists(&self) -> SysResult<bool> {
        Ok(unix_impl::lookup_group_by_name(&self.groupname).is_ok())
    }

    fn gid(&self) -> SysResult<i64> {
        Ok(i64::from(
            unix_impl::lookup_group_by_name(&self.groupname)?.gid,
        ))
    }
}

#[cfg(not(unix))]
impl GroupProvider for DefGroup {
    fn groupname(&self) -> String {
        self.groupname.clone()
    }

    fn exists(&self) -> SysResult<bool> {
        Err("group resource is not supported on this platform".into())
    }

    fn gid(&self) -> SysResult<i64> {
        Err("group.gid is not supported on this platform".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_etc_group_and_passwd() {
        let grp = "root:x:0:\nadm:x:4:syslog,alice\nstaff:x:100:bob,alice\nalice:x:1000:\n";
        assert_eq!(
            parse_groups_for_user("alice", 1000, grp),
            vec!["adm", "alice", "staff"]
        );

        let pw = "root:x:0:0:root:/root:/bin/bash\nalice:x:1000:1000::/home/alice:/bin/zsh\n";
        assert_eq!(parse_shell_from_passwd("alice", pw).unwrap(), "/bin/zsh");
        assert!(parse_shell_from_passwd("missing", pw).is_err());
    }
}
