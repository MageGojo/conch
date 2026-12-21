//! Produce the six independent ELF payloads at build time, never on a user's server.
use std::{env, fs, path::PathBuf, process::Command};

fn main() {
    println!("cargo:rerun-if-changed=server");
    println!("cargo:rerun-if-env-changed=GO");
    let out = PathBuf::from(env::var_os("OUT_DIR").unwrap());
    for (arch, machine) in [("amd64", 62), ("arm64", 183)] {
        let dir = out.join(arch);
        fs::create_dir_all(&dir).unwrap();
        let status = Command::new(env::var_os("GO").unwrap_or_else(|| "go".into()))
            .current_dir("server")
            .env("GOOS", "linux")
            .env("GOARCH", arch)
            .env("CGO_ENABLED", "0")
            .env("GOAMD64", "v1")
            .env("GOARM64", "v8.0")
            .env("GOWORK", "off")
            .env("GOTOOLCHAIN", "local")
            .env("GOFLAGS", "")
            .args([
                "build",
                "-trimpath",
                "-buildvcs=false",
                "-mod=readonly",
                "-ldflags=-s -w -buildid=",
                "-o",
            ])
            .arg(&dir)
            .arg("./cmd/...")
            .status()
            .expect("Go 1.26+ required on build host for the offline servers");
        assert!(status.success(), "could not build linux/{arch} servers");
        for kind in ["sftp", "ftp", "git"] {
            let bytes = fs::read(dir.join(kind)).unwrap();
            assert!(
                bytes.starts_with(b"\x7fELF\x02\x01") && bytes[18] == machine && bytes[19] == 0,
                "invalid {kind}/{arch} payload"
            );
        }
    }
}
