use std::io::{self, Read};
use std::path::Path;
use std::process::{Child, ExitStatus, Stdio};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use crate::{logs, paths, util};

pub(super) struct Core {
    name: &'static str,
    child: Child,
    output: Vec<JoinHandle<Option<&'static str>>>,
    #[cfg(windows)]
    _job: Option<std::os::windows::io::OwnedHandle>,
}

impl Drop for Core {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Core {
    pub(super) fn spawn(name: &'static str, args: &[&str], config: &Path) -> Result<Self, String> {
        let dir = paths::vpn_dir();
        let mut child = util::hidden_command(&dir.join(name).to_string_lossy())
            .args(args)
            .arg(config)
            .current_dir(dir)
            .stdin(Stdio::null())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .map_err(|error| report_io(name, "vpn_start_failed", error))?;
        #[cfg(windows)]
        let job = match attach_job(&child) {
            Ok(job) => Some(job),
            // A quick config check or early fatal error may exit before assignment.
            Err(_) if matches!(child.try_wait(), Ok(Some(_))) => None,
            Err(error) => {
                let _ = child.kill();
                let _ = child.wait();
                return Err(error);
            }
        };
        let mut output = Vec::new();
        if let Some(stdout) = child.stdout.take() {
            output.push(std::thread::spawn(move || read_diagnostic(stdout)));
        }
        if let Some(stderr) = child.stderr.take() {
            output.push(std::thread::spawn(move || read_diagnostic(stderr)));
        }
        Ok(Self {
            name,
            child,
            output,
            #[cfg(windows)]
            _job: job,
        })
    }

    fn exit_status(&mut self) -> Result<Option<ExitStatus>, String> {
        self.child
            .try_wait()
            .map_err(|error| report_io(self.name, "vpn_start_failed", error))
    }

    fn exit_error(&mut self, stage: &str, status: ExitStatus, fallback: &'static str) -> String {
        let mut code = fallback;
        // The process has exited and closed its pipes. Only a fixed error category
        // leaves the reader: engine messages can include server credentials and URLs.
        for reader in self.output.drain(..) {
            if let Ok(Some(known)) = reader.join() {
                code = known;
            }
        }
        logs::error("vpn", &format!("{} {stage} ({status}): {code}", self.name));
        code.into()
    }

    pub(super) fn ensure_running(&mut self) -> Result<(), String> {
        if let Some(status) = self.exit_status()? {
            Err(self.exit_error("exited", status, "vpn_core_exited"))
        } else {
            Ok(())
        }
    }

    pub(super) fn validate(name: &'static str, config: &Path) -> Result<(), String> {
        let args: &[&str] = if name == "xray.exe" {
            &["run", "-test", "-config"]
        } else {
            &["check", "-c"]
        };
        let mut core = Self::spawn(name, args, config)?;
        let deadline = Instant::now() + Duration::from_secs(12);
        loop {
            if let Some(status) = core.exit_status()? {
                return if status.success() {
                    Ok(())
                } else {
                    Err(core.exit_error("config check failed", status, "vpn_config_invalid"))
                };
            }
            if Instant::now() >= deadline {
                logs::error("vpn", &format!("{name} timed out during config check"));
                return Err("vpn_core_check_failed".into());
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}

fn report_io(name: &str, fallback: &str, error: io::Error) -> String {
    logs::error("vpn", &format!("{name}: {error}"));
    match error.kind() {
        io::ErrorKind::PermissionDenied => "vpn_core_access_denied".into(),
        io::ErrorKind::NotFound => "vpn_not_installed".into(),
        _ => fallback.into(),
    }
}

// Drain both pipes throughout the core lifetime. Keep memory bounded even if
// the core prints a very long message, and match across read boundaries.
fn read_diagnostic(mut reader: impl Read) -> Option<&'static str> {
    const OVERLAP: usize = 128;
    let mut buffer = [0u8; 4096 + OVERLAP];
    let mut retained = 0;
    let mut result = None;
    while let Ok(count) = reader.read(&mut buffer[retained..]) {
        if count == 0 {
            break;
        }
        let end = retained + count;
        let text = String::from_utf8_lossy(&buffer[..end]).to_ascii_lowercase();
        if let Some(code) = classify(&text) {
            result = Some(code);
        }
        retained = end.min(OVERLAP);
        buffer.copy_within(end - retained..end, 0);
    }
    result
}

fn classify(text: &str) -> Option<&'static str> {
    if text.contains("permission denied") || text.contains("access is denied") {
        Some("vpn_core_access_denied")
    } else if text.contains("address already in use")
        || text.contains("only one usage of each socket address")
    {
        Some("vpn_port_in_use")
    } else if text.contains("wintun")
        || text.contains("configure tun")
        || text.contains("start inbound/tun")
    {
        Some("vpn_driver_failed")
    } else if text.contains("start dns/") || text.contains("no such host") {
        Some("vpn_core_dns_failed")
    } else {
        None
    }
}

#[cfg(windows)]
fn attach_job(child: &Child) -> Result<std::os::windows::io::OwnedHandle, String> {
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use windows_sys::Win32::System::JobObjects::*;
    let raw = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
    if raw.is_null() {
        return Err(report_io(
            "Windows job",
            "vpn_job_failed",
            std::io::Error::last_os_error(),
        ));
    }
    let job = unsafe { OwnedHandle::from_raw_handle(raw) };
    let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
    info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
    let configured = unsafe {
        SetInformationJobObject(
            raw,
            JobObjectExtendedLimitInformation,
            (&info as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
            std::mem::size_of_val(&info) as u32,
        )
    };
    if configured == 0 || unsafe { AssignProcessToJobObject(raw, child.as_raw_handle()) } == 0 {
        return Err(report_io(
            "Windows job",
            "vpn_job_failed",
            std::io::Error::last_os_error(),
        ));
    }
    Ok(job)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn returns_only_a_fixed_diagnostic_even_across_pipe_chunks() {
        let mut message = vec![b'x'; 4096 + 128 - 6];
        message.extend_from_slice(b"address already in use: vless://PRIVATE-PROFILE");
        assert_eq!(read_diagnostic(message.as_slice()), Some("vpn_port_in_use"));
        assert_eq!(
            read_diagnostic(&b"start dns/udp[bootstrap]: detour to an empty direct outbound"[..]),
            Some("vpn_core_dns_failed")
        );
        assert_eq!(
            read_diagnostic(&b"unknown error vless://PRIVATE-PROFILE"[..]),
            None
        );
    }
}
