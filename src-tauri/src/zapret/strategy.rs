use crate::zapret::engine::{self, Engine};

/// Creates the user list files winws references but that ship empty/absent in
/// the release. Mirrors `:load_user_lists` in service.bat — without these,
/// winws fails with "cannot access ipset file ..." and exits immediately.
pub fn ensure_user_lists() -> std::io::Result<()> {
    ensure_user_lists_for(engine::active())
}

pub fn ensure_user_lists_for(engine: Engine) -> std::io::Result<()> {
    let lists = engine.lists_dir();
    std::fs::create_dir_all(&lists)?;
    for (name, default) in [
        ("ipset-exclude-user.txt", "203.0.113.113/32"),
        ("list-general-user.txt", "domain.example.abc"),
        ("list-exclude-user.txt", "domain.example.abc"),
    ] {
        let path = lists.join(name);
        if !path.exists() {
            std::fs::write(&path, format!("{default}\r\n"))?;
        }
    }
    Ok(())
}

/// Game filter state, mirroring `service.bat` (`utils\game_filter.enabled`):
/// missing file -> disabled (ports collapse to dummy "12"), otherwise the
/// file's first line selects "all" | "tcp" | "udp".
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GameFilter {
    /// off | all | tcp | udp
    pub mode: String,
    pub tcp: String,
    pub udp: String,
}

pub fn game_filter() -> GameFilter {
    game_filter_for(engine::active())
}

pub fn game_filter_for(engine: Engine) -> GameFilter {
    let flag = engine.utils_dir().join("game_filter.enabled");
    let raw = std::fs::read_to_string(&flag).ok().unwrap_or_default();
    let mode = raw
        .lines()
        .find_map(|line| {
            let line = line.trim();
            if line.is_empty() {
                return None;
            }
            if let Some((key, value)) = line.split_once('=') {
                if key.trim().eq_ignore_ascii_case("mode") {
                    return Some(value.trim().to_lowercase());
                }
            }
            Some(line.to_lowercase())
        })
        .unwrap_or_default();

    match mode.as_str() {
        "all" => GameFilter {
            mode: "all".into(),
            tcp: "1024-65535".into(),
            udp: "1024-65535".into(),
        },
        "tcp" => GameFilter {
            mode: "tcp".into(),
            tcp: "1024-65535".into(),
            udp: "12".into(),
        },
        "udp" => GameFilter {
            mode: "udp".into(),
            tcp: "12".into(),
            udp: "1024-65535".into(),
        },
        _ if flag.exists() => GameFilter {
            mode: "udp".into(),
            tcp: "12".into(),
            udp: "1024-65535".into(),
        },
        _ => GameFilter {
            mode: "off".into(),
            tcp: "12".into(),
            udp: "12".into(),
        },
    }
}

pub fn set_game_filter_mode(mode: &str) -> Result<(), String> {
    let utils = engine::active().utils_dir();
    std::fs::create_dir_all(&utils).map_err(|e| e.to_string())?;
    let flag = utils.join("game_filter.enabled");
    match mode {
        "off" => {
            if flag.exists() {
                std::fs::remove_file(&flag).map_err(|e| e.to_string())?;
            }
            Ok(())
        }
        "all" | "tcp" | "udp" => std::fs::write(&flag, mode).map_err(|e| e.to_string()),
        _ => Err(format!("unknown game filter mode: {mode}")),
    }
}

/// Lists strategy bats from the active engine dir, excluding service*.bat.
#[tauri::command]
pub fn list_strategies() -> Result<Vec<String>, String> {
    list_strategies_for(engine::active())
}

pub fn list_strategies_for(engine: Engine) -> Result<Vec<String>, String> {
    let dir = engine.root_dir();
    if !dir.exists() {
        return Ok(Vec::new());
    }
    let mut names: Vec<String> = std::fs::read_dir(&dir)
        .map_err(|e| e.to_string())?
        .filter_map(|e| e.ok())
        .filter_map(|e| e.file_name().into_string().ok())
        .filter(|n| n.to_lowercase().ends_with(".bat") && !n.to_lowercase().starts_with("service"))
        .collect();
    names.sort_by_key(|n| natural_key(n));
    Ok(names)
}

fn natural_key(name: &str) -> String {
    let mut out = String::new();
    let mut digits = String::new();
    for ch in name.chars() {
        if ch.is_ascii_digit() {
            digits.push(ch);
        } else {
            if !digits.is_empty() {
                out.push_str(&format!("{:0>8}", digits));
                digits.clear();
            }
            out.push(ch);
        }
    }
    if !digits.is_empty() {
        out.push_str(&format!("{:0>8}", digits));
    }
    out
}

/// Extracts the winws / winws2 argument list from a strategy .bat for the
/// active engine.
pub fn winws_args(bat_name: &str) -> Result<Vec<String>, String> {
    winws_args_for(engine::active(), bat_name)
}

pub fn winws_args_for(engine: Engine, bat_name: &str) -> Result<Vec<String>, String> {
    let path = engine.root_dir().join(bat_name);
    let content = std::fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;

    let bin = format!("{}\\", engine.bin_dir().display());
    let lists = format!("{}\\", engine.lists_dir().display());
    let root = format!("{}\\", engine.root_dir().display());
    let lua = format!("{}\\", engine.lua_dir().display());
    parse_winws_args(
        &content,
        engine.exe_name(),
        &bin,
        &lists,
        &root,
        &lua,
        &game_filter_for(engine),
    )
}

/// Joins a `cmd` command that starts at `start` and is continued with `^`.
///
/// Flowseal 2.0.0-rc2 inserts blank lines between continued groups. Those
/// lines are not the end of the command: skip them, and stop at the first
/// non-empty line that does not end with `^` (that line is included).
fn join_continued_command(lines: &[&str], start: usize) -> String {
    let mut joined = String::new();
    let mut idx = start;
    while idx < lines.len() {
        let line = lines[idx].trim();
        if line.is_empty() {
            idx += 1;
            continue;
        }
        let continued = line.ends_with('^');
        let body = if continued {
            line.trim_end_matches('^').trim_end()
        } else {
            line
        };
        if !joined.is_empty() && !body.is_empty() {
            joined.push(' ');
        }
        joined.push_str(body);
        if !continued {
            break;
        }
        idx += 1;
    }
    joined
}

/// Pure parsing core, separated from the filesystem for testability.
///
/// `exe_name` is the active engine binary (`winws.exe` or `winws2.exe`).
/// The launch line is the first line that contains that exact name.
fn parse_winws_args(
    content: &str,
    exe_name: &str,
    bin: &str,
    lists: &str,
    root: &str,
    lua: &str,
    gf: &GameFilter,
) -> Result<Vec<String>, String> {
    let lines: Vec<&str> = content.lines().collect();
    let needle = exe_name.to_ascii_lowercase();
    let start_idx = lines
        .iter()
        .position(|l| l.to_lowercase().contains(&needle))
        .ok_or_else(|| format!("{exe_name} launch line not found in strategy file"))?;

    let joined = join_continued_command(&lines, start_idx);

    let lower = joined.to_lowercase();
    let marker = lower
        .find(&needle)
        .ok_or_else(|| format!("{exe_name} launch line not found in strategy file"))?;
    let mut rest = &joined[marker + needle.len()..];
    rest = rest.strip_prefix('"').unwrap_or(rest);

    // Flowseal zapret2 bats write `--lua-init=@\"%LUA%file.lua\"`. Normalize
    // the cmd-style escapes to real quotes before tokenizing, otherwise we
    // leave stray backslashes and winws2 fails to load Lua (immediate exit).
    let rest = rest.replace("@\\\"", "@\"").replace("\\\"", "\"");

    let tokens = tokenize(&rest);
    let args: Vec<String> = tokens
        .into_iter()
        .map(|t| {
            t.replace("%BIN%", bin)
                .replace("%LISTS%", lists)
                .replace("%LUA%", lua)
                .replace("%~dp0", root)
                .replace("%GameFilterTCP%", &gf.tcp)
                .replace("%GameFilterUDP%", &gf.udp)
                .replace(
                    "%GameFilter%",
                    if gf.mode == "off" { "12" } else { "1024-65535" },
                )
        })
        .collect();

    if args.is_empty() {
        return Err("strategy produced an empty argument list".into());
    }
    Ok(args)
}

/// Splits a command tail into tokens, honouring double quotes (quotes are
/// stripped, their content kept verbatim including spaces).
fn tokenize(input: &str) -> Vec<String> {
    let mut tokens = Vec::new();
    let mut current = String::new();
    let mut in_quotes = false;
    for ch in input.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !current.is_empty() {
                    tokens.push(std::mem::take(&mut current));
                }
            }
            c => current.push(c),
        }
    }
    if !current.is_empty() {
        tokens.push(current);
    }
    tokens
}

/// Argument list stored in the zapret service ImagePath.
///
/// Zapret 2 follows Flowseal `service.bat`: a bare `--chdir` (winws2 changes
/// to EXEDIR, which is `bin\`) and paths relative to that directory. LocalSystem
/// otherwise starts in System32, and `blobs.lua` opens `.bin` files from the
/// working directory and from EXEDIR. Relative paths also keep spaces in the
/// install directory inside the quoted executable path only.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn service_launch_args(engine: Engine, bat_name: &str) -> Result<Vec<String>, String> {
    let path = engine.root_dir().join(bat_name);
    let content = std::fs::read_to_string(&path)
        .map_err(|e| format!("cannot read {}: {e}", path.display()))?;
    service_launch_args_from(engine, &content, &game_filter_for(engine))
}

fn service_launch_args_from(
    engine: Engine,
    content: &str,
    gf: &GameFilter,
) -> Result<Vec<String>, String> {
    let (bin, lists, root, lua, chdir) = match engine {
        Engine::Zapret2 => (
            ".\\".to_string(),
            "..\\lists\\".to_string(),
            "..\\".to_string(),
            "..\\lua\\".to_string(),
            true,
        ),
        Engine::Zapret1 => (
            format!("{}\\", engine.bin_dir().display()),
            format!("{}\\", engine.lists_dir().display()),
            format!("{}\\", engine.root_dir().display()),
            format!("{}\\", engine.lua_dir().display()),
            false,
        ),
    };
    let mut args = parse_winws_args(content, engine.exe_name(), &bin, &lists, &root, &lua, gf)?;
    if chdir {
        args.insert(0, "--chdir".to_string());
    }
    Ok(args)
}

/// One ImagePath value: quoted executable plus arguments. Quote an argument
/// only when it contains whitespace, so `CommandLineToArgvW` keeps values
/// such as `--name=GameFilter UDP` together. A trailing backslash before a
/// closing quote would escape that quote, so backslashes alone are not quoted.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn service_args_string(args: &[String]) -> String {
    args.iter()
        .map(|arg| quote_service_arg(arg))
        .collect::<Vec<_>>()
        .join(" ")
}

fn quote_service_arg(arg: &str) -> String {
    if !arg.chars().any(char::is_whitespace) {
        return arg.to_string();
    }
    if let Some((key, value)) = arg.split_once('=') {
        if value.chars().any(char::is_whitespace) && !key.chars().any(char::is_whitespace) {
            return format!("{key}=\"{value}\"");
        }
    }
    format!("\"{arg}\"")
}

/// `sc create` / `sc config` binPath value, including the quotes around the exe.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn service_image_path(exe: &std::path::Path, args: &[String]) -> String {
    let mut line = format!("\"{}\"", exe.display());
    let rest = service_args_string(args);
    if !rest.is_empty() {
        line.push(' ');
        line.push_str(&rest);
    }
    line
}

/// Splits a service ImagePath the way `CommandLineToArgvW` does.
#[cfg(any(windows, test))]
pub fn parse_command_line(input: &str) -> Vec<String> {
    let mut args = Vec::new();
    let mut current = String::new();
    let mut chars = input.chars().peekable();
    let mut in_quotes = false;
    let mut started = false;
    while let Some(ch) = chars.next() {
        match ch {
            '\\' => {
                let mut slashes = 1usize;
                while chars.peek() == Some(&'\\') {
                    slashes += 1;
                    chars.next();
                }
                if chars.peek() == Some(&'"') {
                    current.push_str(&"\\".repeat(slashes / 2));
                    if slashes % 2 == 1 {
                        current.push('"');
                        chars.next();
                    } else {
                        in_quotes = !in_quotes;
                        chars.next();
                    }
                    started = true;
                } else {
                    current.push_str(&"\\".repeat(slashes));
                    started = true;
                }
            }
            '"' => {
                in_quotes = !in_quotes;
                started = true;
            }
            c if c.is_whitespace() && !in_quotes => {
                if started {
                    args.push(std::mem::take(&mut current));
                    started = false;
                }
            }
            c => {
                current.push(c);
                started = true;
            }
        }
    }
    if started {
        args.push(current);
    }
    args
}

pub fn same_exe_path(left: &std::path::Path, right: &std::path::Path) -> bool {
    normalize_path_key(left) == normalize_path_key(right)
}

fn normalize_path_key(path: &std::path::Path) -> String {
    path.to_string_lossy()
        .trim_start_matches(r"\\?\")
        .replace('/', "\\")
        .trim_end_matches('\\')
        .to_ascii_lowercase()
}

/// True when the executable in a service ImagePath is `exe`.
#[cfg(any(windows, test))]
pub fn image_path_targets_exe(image: &str, exe: &std::path::Path) -> bool {
    parse_command_line(image.trim())
        .first()
        .is_some_and(|got| same_exe_path(std::path::Path::new(got), exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    // Real fragment of Flowseal's general.bat (1.9.9a), shortened. Kept as the
    // v1 regression: no blank lines inside the `^` continuation.
    const GENERAL_BAT: &str = "@echo off\r\nchcp 65001 > nul\r\n\r\ncd /d \"%~dp0\"\r\nset \"BIN=%~dp0bin\\\"\r\nset \"LISTS=%~dp0lists\\\"\r\n\r\nstart \"zapret: %~n0\" /min \"%BIN%winws.exe\" --wf-tcp=80,443,%GameFilterTCP% --wf-udp=443,%GameFilterUDP% ^\r\n--filter-udp=443 --hostlist=\"%LISTS%list-general.txt\" --dpi-desync=fake --dpi-desync-repeats=6 --dpi-desync-fake-quic=\"%BIN%quic_initial_www_google_com.bin\" --new ^\r\n--filter-tcp=80,443 --hostlist=\"%LISTS%list-general-user.txt\" --dpi-desync=multisplit --dpi-desync-split-pos=1\r\n";

    /// Lines 17–21 and 94–100 of Flowseal `general.bat` 2.0.0-rc2.
    /// Blank lines sit inside the `^` continuation and must not end it.
    const GENERAL_V2_BAT: &str = r#"start "zapret: %~n0" /min "%BIN%winws2.exe" --wf-tcp-out=80,443,2053,2083,2087,2096,8443,%GameFilterTCP% --wf-udp-out=443,19294-19344,50000-50100,%GameFilterUDP% ^

--lua-init=@"%LUA%blobs.lua" ^
--lua-init=@"%LUA%zapret-lib.lua" ^
--lua-init=@"%LUA%zapret-antidpi.lua" ^

--name="GameFilter UDP" ^
--filter-udp=%GameFilterUDP% ^
--ipset="%LISTS%ipset-all.txt" ^
--import=i ^
--out-range=-n2 ^
--payload=all ^
--lua-desync=fake:blob=ACTIVE_GAME:repeats=12:payload=all
"#;

    fn gf_off() -> GameFilter {
        GameFilter {
            mode: "off".into(),
            tcp: "12".into(),
            udp: "12".into(),
        }
    }

    fn parse_v1(content: &str, gf: &GameFilter) -> Vec<String> {
        parse_winws_args(
            content,
            "winws.exe",
            "C:\\EasyZapret\\zapret\\bin\\",
            "C:\\EasyZapret\\zapret\\lists\\",
            "C:\\EasyZapret\\zapret\\",
            "C:\\EasyZapret\\zapret\\lua\\",
            gf,
        )
        .unwrap()
    }

    fn parse_v2(content: &str) -> Vec<String> {
        parse_winws_args(
            content,
            "winws2.exe",
            "C:\\EasyZapret\\zapret2\\bin\\",
            "C:\\EasyZapret\\zapret2\\lists\\",
            "C:\\EasyZapret\\zapret2\\",
            "C:\\EasyZapret\\zapret2\\lua\\",
            &gf_off(),
        )
        .unwrap()
    }

    fn fixture(engine: &str, name: &str) -> String {
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("tests/fixtures")
            .join(engine)
            .join(name);
        std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("read {}: {e}", path.display()))
    }

    fn assert_profiles_and_lua(content: &str, args: &[String]) {
        assert_eq!(
            args.iter().filter(|a| a.starts_with("--lua-init=")).count(),
            content.matches("--lua-init=").count(),
            "dropped a --lua-init"
        );
        assert_eq!(
            args.iter()
                .filter(|a| a.starts_with("--lua-desync="))
                .count(),
            content.matches("--lua-desync=").count(),
            "dropped a --lua-desync"
        );
        assert_eq!(
            args.iter().filter(|a| a.starts_with("--name=")).count(),
            content.matches("--name=").count(),
            "dropped a profile"
        );
        for line in content.lines() {
            let line = line.trim().trim_end_matches('^').trim();
            let Some(rest) = line.strip_prefix("--name=\"") else {
                continue;
            };
            let Some(end) = rest.find('"') else { continue };
            let expected = format!("--name={}", &rest[..end]);
            assert!(
                args.iter().any(|a| a == &expected),
                "missing profile {expected}"
            );
        }
        let last = content
            .lines()
            .rev()
            .find(|l| !l.trim().is_empty())
            .unwrap()
            .trim()
            .trim_end_matches('^')
            .trim();
        assert_eq!(args.last().map(String::as_str), Some(last));
        assert!(args.iter().all(|a| !a.contains('^')));
    }

    #[test]
    fn parses_general_bat() {
        let args = parse_v1(GENERAL_BAT, &gf_off());

        assert_eq!(args[0], "--wf-tcp=80,443,12");
        assert_eq!(args[1], "--wf-udp=443,12");
        assert!(args
            .contains(&"--hostlist=C:\\EasyZapret\\zapret\\lists\\list-general.txt".to_string()));
        assert!(args.contains(
            &"--dpi-desync-fake-quic=C:\\EasyZapret\\zapret\\bin\\quic_initial_www_google_com.bin"
                .to_string()
        ));
        assert!(!args.iter().any(|a| a == "^"));
        assert_eq!(args.iter().filter(|a| *a == "--new").count(), 1);
        assert_eq!(args.last().unwrap(), "--dpi-desync-split-pos=1");
    }

    #[test]
    fn parses_real_v1_general_bat() {
        let content = fixture("zapret1", "general.bat");
        let args = parse_v1(&content, &gf_off());

        assert_eq!(args[0], "--wf-tcp=80,443,2053,2083,2087,2096,8443,12");
        assert_eq!(args[1], "--wf-udp=443,19294-19344,50000-50100,12");
        assert!(args.contains(
            &"--dpi-desync-fake-quic=C:\\EasyZapret\\zapret\\bin\\quic_initial_www_google_com.bin"
                .to_string()
        ));
        assert!(args.contains(
            &"--dpi-desync-fake-unknown-udp=C:\\EasyZapret\\zapret\\bin\\ACTIVE_GAME_UDP.bin"
                .to_string()
        ));
        assert_eq!(args.iter().filter(|a| *a == "--new").count(), 8);
        assert_eq!(args.last().unwrap(), "--dpi-desync-cutoff=n2");
        assert!(parse_winws_args(
            &content,
            "winws2.exe",
            "B\\",
            "L\\",
            "R\\",
            "Lua\\",
            &gf_off(),
        )
        .is_err());
    }

    #[test]
    fn parses_zapret2_bat_with_lua() {
        let args = parse_v2(GENERAL_V2_BAT);

        assert_eq!(args[0], "--wf-tcp-out=80,443,2053,2083,2087,2096,8443,12");
        assert!(args.contains(&"--lua-init=@C:\\EasyZapret\\zapret2\\lua\\blobs.lua".to_string()));
        assert!(
            args.contains(&"--lua-init=@C:\\EasyZapret\\zapret2\\lua\\zapret-lib.lua".to_string())
        );
        assert!(args
            .contains(&"--lua-init=@C:\\EasyZapret\\zapret2\\lua\\zapret-antidpi.lua".to_string()));
        assert!(args.iter().any(|a| a == "--name=GameFilter UDP"));
        assert_eq!(
            args.iter().filter(|a| a.starts_with("--lua-init=")).count(),
            3
        );
        assert_eq!(
            args.last().unwrap(),
            "--lua-desync=fake:blob=ACTIVE_GAME:repeats=12:payload=all"
        );
    }

    #[test]
    fn parses_rc2_general_alt5_and_youtube_ws2() {
        let cases = [
            (
                "general.bat",
                3,
                "--lua-desync=fake:blob=ACTIVE_GAME:repeats=12:payload=all",
            ),
            (
                "general (ALT5).bat",
                3,
                "--lua-desync=fake:blob=ACTIVE_GAME:repeats=14:payload=all",
            ),
            (
                "general (YouTube WS2).bat",
                4,
                "--lua-desync=fake:blob=ACTIVE_GAME:repeats=10:payload=all",
            ),
        ];
        for (name, lua_inits, last) in cases {
            let content = fixture("zapret2", name);
            let args = parse_v2(&content);
            assert_profiles_and_lua(&content, &args);
            assert_eq!(
                args.iter().filter(|a| a.starts_with("--lua-init=")).count(),
                lua_inits,
                "{name}"
            );
            assert_eq!(args.last().map(String::as_str), Some(last), "{name}");
            assert!(args.iter().any(|a| a == "--name=GameFilter UDP"), "{name}");
            assert!(args.iter().any(|a| a == "--name=Domain Quic"), "{name}");
            assert!(
                args.contains(&"--lua-init=@C:\\EasyZapret\\zapret2\\lua\\blobs.lua".to_string()),
                "{name}"
            );
        }
        let ws2 = parse_v2(&fixture("zapret2", "general (YouTube WS2).bat"));
        assert!(ws2.contains(
            &"--lua-init=@C:\\EasyZapret\\zapret2\\lua\\wssize-compensate.lua".to_string()
        ));
    }

    #[test]
    fn parses_every_rc2_strategy() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/zapret2");
        let mut names: Vec<String> = std::fs::read_dir(&dir)
            .unwrap()
            .map(|e| e.unwrap().file_name().into_string().unwrap())
            .filter(|n| n.to_lowercase().ends_with(".bat"))
            .collect();
        names.sort();
        assert_eq!(names.len(), 26, "{names:?}");
        for name in &names {
            let content = fixture("zapret2", name);
            let args = parse_v2(&content);
            assert!(!args.is_empty(), "{name}");
            assert_profiles_and_lua(&content, &args);
            assert!(
                args[0].starts_with("--wf-tcp"),
                "{name} started at {}",
                args[0]
            );
        }
    }

    #[test]
    fn game_filter_substitution() {
        let gf = GameFilter {
            mode: "all".into(),
            tcp: "1024-65535".into(),
            udp: "1024-65535".into(),
        };
        let args = parse_v1(GENERAL_BAT, &gf);
        assert_eq!(args[0], "--wf-tcp=80,443,1024-65535");
        assert_eq!(args[1], "--wf-udp=443,1024-65535");
    }

    #[test]
    fn service_args_quoting() {
        let args = vec![
            "--wf-tcp=80,443".to_string(),
            "--hostlist=C:\\EasyZapret\\zapret\\lists\\list-general.txt".to_string(),
            "--name=GameFilter UDP".to_string(),
            "--hostlist=C:\\Program Files\\EasyZapret\\lists\\list-general.txt".to_string(),
        ];
        assert_eq!(
            service_args_string(&args),
            "--wf-tcp=80,443 --hostlist=C:\\EasyZapret\\zapret\\lists\\list-general.txt --name=\"GameFilter UDP\" --hostlist=\"C:\\Program Files\\EasyZapret\\lists\\list-general.txt\""
        );
    }

    #[test]
    fn zapret2_service_uses_chdir_and_relative_paths() {
        let content = fixture("zapret2", "general.bat");
        let args = service_launch_args_from(Engine::Zapret2, &content, &gf_off()).unwrap();
        assert_eq!(args[0], "--chdir");
        assert_eq!(
            args.iter().filter(|a| a.starts_with("--lua-init=")).count(),
            3
        );
        assert!(args.iter().any(|a| a == "--lua-init=@..\\lua\\blobs.lua"));
        assert!(args
            .iter()
            .any(|a| a == "--lua-init=@..\\lua\\zapret-lib.lua"));
        assert!(args
            .iter()
            .any(|a| a == "--lua-init=@..\\lua\\zapret-antidpi.lua"));
        assert!(args.iter().any(|a| a == "--name=GameFilter UDP"));
        assert!(args.iter().any(|a| a.contains("..\\lists\\")));
        assert!(!args.iter().any(|a| a.contains(":\\")));
        assert_eq!(
            args.last().map(String::as_str),
            Some("--lua-desync=fake:blob=ACTIVE_GAME:repeats=12:payload=all")
        );

        let exe = std::path::Path::new("C:\\Program Files\\EasyZapret\\zapret2\\bin\\winws2.exe");
        let image = service_image_path(exe, &args);
        let parsed = parse_command_line(&image);
        assert!(same_exe_path(std::path::Path::new(&parsed[0]), exe));
        assert_eq!(parsed[1], "--chdir");
        assert!(parsed.iter().any(|a| a == "--name=GameFilter UDP"));
        assert!(parsed.iter().any(|a| a == "--lua-init=@..\\lua\\blobs.lua"));
        assert!(image_path_targets_exe(&image, exe));
        assert!(!image_path_targets_exe(
            &image,
            std::path::Path::new("C:\\Program Files\\EasyZapret\\zapret\\bin\\winws.exe")
        ));
    }

    #[test]
    fn zapret1_service_keeps_absolute_paths_without_chdir() {
        let content = fixture("zapret1", "general.bat");
        let args = service_launch_args_from(Engine::Zapret1, &content, &gf_off()).unwrap();
        assert!(!args.iter().any(|a| a == "--chdir"));
        assert!(args[0].starts_with("--wf-tcp="));
        assert_eq!(
            args.last().map(String::as_str),
            Some("--dpi-desync-cutoff=n2")
        );
    }

    #[test]
    fn natural_sort_pads_digits() {
        let mut names = [
            "general (ALT10).bat".to_string(),
            "general (ALT2).bat".to_string(),
            "general (ALT).bat".to_string(),
            "general.bat".to_string(),
        ];
        names.sort_by_key(|n| natural_key(n));
        assert_eq!(names[0], "general (ALT).bat");
        assert_eq!(names[1], "general (ALT2).bat");
        assert_eq!(names[2], "general (ALT10).bat");
    }
}
