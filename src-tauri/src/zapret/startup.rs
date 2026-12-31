use std::time::Duration;

pub(super) const BUSY: &str = "windivert_busy";

// FWP_E_IN_USE. Exit code 10 alone can also mean other WinDivert failures.
pub(super) fn filter_busy(output: &str) -> bool {
    let text = output.to_ascii_lowercase();
    text.contains("0x8032000a")
        || text.contains("2150760458")
        || text.contains("fwp_e_in_use")
        || (text.contains("windivert: error opening filter")
            && text.contains("object is referenced by other objects"))
}

pub(super) fn retry<T>(start: impl FnMut() -> Result<T, String>) -> Result<T, String> {
    retry_with(start, |delay| {
        crate::logs::append("zapret", &format!("WFP filter busy, retrying in {delay:?}"));
        std::thread::sleep(delay);
    })
}

fn retry_with<T>(
    mut start: impl FnMut() -> Result<T, String>,
    mut wait: impl FnMut(Duration),
) -> Result<T, String> {
    for delay in [750, 2000] {
        match start() {
            Err(error) if error == BUSY => wait(Duration::from_millis(delay)),
            result => return result,
        }
    }
    start()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recognizes_both_launch_modes() {
        assert!(filter_busy("windivert: error opening filter: The object is referenced by other objects so cannot be deleted."));
        assert!(filter_busy("WIN32_EXIT_CODE : 2150760458 (0x8032000a)"));
        assert!(filter_busy("StartService FAILED 2150760458"));
        assert!(filter_busy("0x8032000A"));
        assert!(!filter_busy(
            "exit code: 10 | windivert: error opening filter: Access denied"
        ));
        assert!(!filter_busy("WIN32_EXIT_CODE : 5 (0x5)"));
    }

    #[test]
    fn retries_only_busy_and_stops_on_success() {
        let mut results = [Err(BUSY.to_string()), Ok(42)].into_iter();
        let mut waits = Vec::new();
        let result = retry_with(|| results.next().unwrap(), |delay| waits.push(delay));
        assert_eq!(result, Ok(42));
        assert_eq!(waits, [Duration::from_millis(750)]);
        let denied = Err::<(), _>("access denied".to_string());
        assert_eq!(retry_with(|| denied.clone(), |_| panic!()), denied);
    }

    #[test]
    fn persistent_conflict_is_bounded() {
        let mut attempts = 0;
        let result = retry_with(
            || {
                attempts += 1;
                Err::<(), _>(BUSY.to_string())
            },
            |_| {},
        );
        assert_eq!(result.unwrap_err(), BUSY);
        assert_eq!(attempts, 3);
    }
}
