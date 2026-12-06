use crate::platform::{KernelParamProvider, SysResult};

pub struct DefKernelParam {
    key: String,
}

impl DefKernelParam {
    pub fn new(key: &str) -> Self {
        Self {
            key: key.to_string(),
        }
    }
}

/// Converts a sysctl key (e.g. `net.ipv4.ip_forward`) to a safe relative path under `/proc/sys/`.
pub fn sysctl_key_to_relpath(key: &str) -> SysResult<String> {
    if key.is_empty() {
        return Err("empty kernel-param key".into());
    }
    if key.starts_with('/') || key.contains('\0') || key.contains('\\') {
        return Err(format!("invalid kernel-param key: {key:?}"));
    }
    let replaced = key.replace('.', "/");
    for seg in replaced.split('/') {
        if seg.is_empty() || seg == "." || seg == ".." {
            return Err(format!("invalid kernel-param key: {key:?}"));
        }
    }
    Ok(replaced)
}

impl KernelParamProvider for DefKernelParam {
    fn key(&self) -> String {
        self.key.clone()
    }

    #[cfg(target_os = "linux")]
    fn value(&self) -> SysResult<String> {
        let rel = sysctl_key_to_relpath(&self.key)?;
        let path = format!("/proc/sys/{rel}");
        let raw = std::fs::read_to_string(&path).map_err(|e| format!("open {path}: {e}"))?;
        Ok(raw.trim().to_string())
    }

    #[cfg(not(target_os = "linux"))]
    fn value(&self) -> SysResult<String> {
        Err("kernel-param resource is only supported on Linux (/proc/sys)".into())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rejects_traversal_in_sysctl_keys() {
        assert_eq!(
            sysctl_key_to_relpath("kernel.ostype").unwrap(),
            "kernel/ostype"
        );
        assert!(sysctl_key_to_relpath("../etc/passwd").is_err());
        assert!(sysctl_key_to_relpath("/etc/passwd").is_err());
        assert!(sysctl_key_to_relpath("kernel..ostype").is_err());
        assert!(sysctl_key_to_relpath("").is_err());
    }
}
