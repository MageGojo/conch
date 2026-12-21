//! Only the chosen service and architecture cross the SSH connection.
use super::hash;
use std::sync::OnceLock;

pub(super) const VERSION: &str = "2.0.0";
#[derive(Clone, Copy)]
pub(super) struct Image {
    pub arch: &'static str,
    pub bytes: &'static [u8],
    pub sha: &'static str,
}
macro_rules! elf {
    ($arch:literal,$kind:literal) => {{
        static SHA: OnceLock<String> = OnceLock::new();
        let bytes = include_bytes!(concat!(env!("OUT_DIR"), "/", $arch, "/", $kind));
        Image {
            arch: $arch,
            bytes,
            sha: SHA.get_or_init(|| hash(&bytes[..])),
        }
    }};
}
pub(super) fn image(kind: &str, arch: &str) -> Option<Image> {
    Some(match (kind, arch) {
        ("ftp", "amd64") => elf!("amd64", "ftp"),
        ("ftp", "arm64") => elf!("arm64", "ftp"),
        ("sftp", "amd64") => elf!("amd64", "sftp"),
        ("sftp", "arm64") => elf!("arm64", "sftp"),
        ("git", "amd64") => elf!("amd64", "git"),
        ("git", "arm64") => elf!("arm64", "git"),
        _ => return None,
    })
}
pub(super) fn architecture(output: &str) -> Option<&'static str> {
    match output.trim() {
        "Linux x86_64" | "Linux amd64" => Some("amd64"),
        "Linux aarch64" | "Linux arm64" => Some("arm64"),
        _ => None,
    }
}

// The entry point checks its private ownership receipt as well. Never source shell files.
pub(crate) fn launch(kind: &str) -> String {
    let arm = image(kind, "arm64").unwrap().sha;
    let x86 = image(kind, "amd64").unwrap().sha;
    format!(
        r#"p="$HOME/.conch-services-v2/{kind}/server"; test ! -L "$p" && test -f "$p" && test -x "$p" || exit 125; h=$(sha256sum <"$p") || exit 125; case "$h" in {arm}*|{x86}*) ;; *) exit 125 ;; esac; exec "$p""#
    )
}
