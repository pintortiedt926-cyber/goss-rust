use std::fs::{self, File};
use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use crate::platform::{FileProvider, SysResult};
use crate::template::sprig::hex_lower;

pub struct DefFile {
    path: String,
    init_err: Option<String>,
    real_path: OnceLock<SysResult<PathBuf>>,
    #[allow(dead_code)]
    cmd_timeout_ms: u64,
}

impl DefFile {
    pub fn new(raw_path: &str, cmd_timeout_ms: u64) -> Self {
        if raw_path.starts_with('~') {
            Self {
                path: raw_path.to_string(),
                init_err: None,
                real_path: OnceLock::new(),
                cmd_timeout_ms,
            }
        } else {
            match make_abs(Path::new(raw_path)) {
                Ok(abs) => Self {
                    path: abs.to_string_lossy().into_owned(),
                    init_err: None,
                    real_path: OnceLock::new(),
                    cmd_timeout_ms,
                },
                Err(e) => Self {
                    path: raw_path.to_string(),
                    init_err: Some(e),
                    real_path: OnceLock::new(),
                    cmd_timeout_ms,
                },
            }
        }
    }

    fn resolve(&self) -> SysResult<&PathBuf> {
        if let Some(ref e) = self.init_err {
            return Err(e.clone());
        }
        self.real_path
            .get_or_init(|| expand_tilde(&self.path))
            .as_ref()
            .map_err(Clone::clone)
    }

    fn compute_hash<D: md5::Digest + Default>(&self) -> SysResult<String> {
        let p = self.resolve()?;
        let mut fh = File::open(p).map_err(|e| format!("open {}: {e}", p.display()))?;
        let mut hasher = D::default();
        let mut buf = [0u8; 65_536];
        loop {
            let n = fh
                .read(&mut buf)
                .map_err(|e| format!("read {}: {e}", p.display()))?;
            if n == 0 {
                break;
            }
            hasher.update(&buf[..n]);
        }
        Ok(hex_lower(&hasher.finalize()))
    }
}

impl FileProvider for DefFile {
    fn path(&self) -> String {
        self.path.clone()
    }

    fn exists(&self) -> SysResult<bool> {
        let p = self.resolve()?;
        match fs::symlink_metadata(p) {
            Ok(_) => Ok(true),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(false),
            Err(e) => Err(format!("lstat {}: {e}", p.display())),
        }
    }

    fn contents(&self) -> SysResult<Box<dyn Read>> {
        let p = self.resolve()?;
        let fh = File::open(p).map_err(|e| format!("open {}: {e}", p.display()))?;
        Ok(Box::new(fh))
    }

    fn size(&self) -> SysResult<i64> {
        let p = self.resolve()?;
        let meta = fs::symlink_metadata(p).map_err(|e| format!("lstat {}: {e}", p.display()))?;
        Ok(meta.len() as i64)
    }

    fn filetype(&self) -> SysResult<String> {
        let p = self.resolve()?;
        let meta = fs::symlink_metadata(p).map_err(|e| format!("lstat {}: {e}", p.display()))?;
        let ft = meta.file_type();
        if ft.is_symlink() {
            return Ok("symlink".into());
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::FileTypeExt;
            if ft.is_char_device() {
                return Ok("character-device".into());
            }
            if ft.is_block_device() {
                return Ok("block-device".into());
            }
            if ft.is_fifo() {
                return Ok("pipe".into());
            }
            if ft.is_socket() {
                return Ok("socket".into());
            }
        }
        if ft.is_dir() {
            return Ok("directory".into());
        }
        Ok("file".into())
    }

    fn linked_to(&self) -> SysResult<String> {
        let p = self.resolve()?;
        let target = fs::read_link(p).map_err(|e| format!("readlink {}: {e}", p.display()))?;
        Ok(target.to_string_lossy().into_owned())
    }

    fn md5(&self) -> SysResult<String> {
        self.compute_hash::<md5::Md5>()
    }

    fn sha256(&self) -> SysResult<String> {
        self.compute_hash::<sha2::Sha256>()
    }

    fn sha512(&self) -> SysResult<String> {
        self.compute_hash::<sha2::Sha512>()
    }

    #[cfg(unix)]
    fn mode(&self) -> SysResult<String> {
        use std::os::unix::fs::MetadataExt;
        let p = self.resolve()?;
        let meta = fs::symlink_metadata(p).map_err(|e| format!("lstat {}: {e}", p.display()))?;
        Ok(format!("{:04o}", meta.mode() & 0o7777))
    }

    #[cfg(unix)]
    fn owner(&self) -> SysResult<String> {
        let uid = self.uid()?;
        crate::platform::user_group::lookup_username_by_uid(uid as u32, self.cmd_timeout_ms)
    }

    #[cfg(unix)]
    fn uid(&self) -> SysResult<i64> {
        use std::os::unix::fs::MetadataExt;
        let p = self.resolve()?;
        let meta = fs::symlink_metadata(p).map_err(|e| format!("lstat {}: {e}", p.display()))?;
        Ok(i64::from(meta.uid()))
    }

    #[cfg(unix)]
    fn group(&self) -> SysResult<String> {
        let gid = self.gid()?;
        crate::platform::user_group::lookup_groupname_by_gid(gid as u32, self.cmd_timeout_ms)
    }

    #[cfg(unix)]
    fn gid(&self) -> SysResult<i64> {
        use std::os::unix::fs::MetadataExt;
        let p = self.resolve()?;
        let meta = fs::symlink_metadata(p).map_err(|e| format!("lstat {}: {e}", p.display()))?;
        Ok(i64::from(meta.gid()))
    }

    // Matches upstream system/file_windows.go
    #[cfg(not(unix))]
    fn mode(&self) -> SysResult<String> {
        Ok("-1".into())
    }

    #[cfg(not(unix))]
    fn owner(&self) -> SysResult<String> {
        Ok("-1".into())
    }

    #[cfg(not(unix))]
    fn uid(&self) -> SysResult<i64> {
        Ok(-1)
    }

    #[cfg(not(unix))]
    fn group(&self) -> SysResult<String> {
        Ok("-1".into())
    }

    #[cfg(not(unix))]
    fn gid(&self) -> SysResult<i64> {
        Ok(-1)
    }
}

fn make_abs(path: &Path) -> SysResult<PathBuf> {
    let joined = if path.is_absolute() {
        path.to_path_buf()
    } else {
        std::env::current_dir()
            .map_err(|e| e.to_string())?
            .join(path)
    };
    Ok(clean_path(&joined))
}

/// Lexical path normalization matching Go `filepath.Clean` (without resolving symlinks).
fn clean_path(path: &Path) -> PathBuf {
    use std::path::Component;
    let mut out = PathBuf::new();
    for comp in path.components() {
        match comp {
            Component::CurDir => {}
            Component::ParentDir => {
                if !out.pop() {
                    out.push(comp.as_os_str());
                }
            }
            other => out.push(other.as_os_str()),
        }
    }
    if out.as_os_str().is_empty() {
        PathBuf::from(".")
    } else {
        out
    }
}

fn expand_tilde(path: &str) -> SysResult<PathBuf> {
    if !path.starts_with('~') {
        return Ok(PathBuf::from(path));
    }
    let mut parts = path.splitn(2, '/');
    let head = parts.next().unwrap_or("~");
    let rest = parts.next();

    let home = if head == "~" {
        crate::platform::user_group::current_user_home()?
    } else {
        let username = &head[1..];
        crate::platform::user_group::lookup_user_home(username)?
    };
    let joined = match rest {
        Some(r) if !r.is_empty() => PathBuf::from(home).join(r),
        _ => PathBuf::from(home),
    };
    make_abs(&joined)
}
