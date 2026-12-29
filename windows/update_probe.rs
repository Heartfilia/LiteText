//! CI-only editor stand-in. Use the production GUI-side handshake with the
//! packaged LiteText helper, without starting a desktop session or networking.
#[path = "../src/update_handoff.rs"]
#[allow(dead_code, unused_imports)] // Only the GUI half of the protocol is used.
mod handoff;

use std::{
    env, fs, io,
    process::{Command, Stdio},
    thread,
    time::Duration,
};

fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    match args.next().as_deref().and_then(|a| a.to_str()) {
        Some("handoff") => {
            let mut helper = Command::new(args.next().unwrap());
            helper
                .arg("--litetext-install-update")
                .arg("plan.json")
                .args(["--litetext-window", "smoke"])
                .stdin(Stdio::null())
                .stdout(Stdio::null())
                .stderr(Stdio::null());
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                helper.creation_flags(0x08000008);
            }
            let mut pending = handoff::spawn(&mut helper)?;
            while !pending.poll()? {
                thread::sleep(Duration::from_millis(20));
            }
            pending.commit()?;
            // Keep the executable mapped after consent, without holding any
            // file locks. The helper must not begin the transaction yet.
            thread::sleep(Duration::from_millis(400));
            let log = fs::read_to_string("profile/.litetext/update-install.log")?;
            assert!(log.contains("helper started") && !log.contains("waiting for update"));
            Ok(())
        }
        Some("--litetext-update-ack") => {
            let ack = args.next().unwrap();
            assert_eq!(args.next().unwrap(), "--litetext-window");
            assert_eq!(args.next().unwrap(), "smoke");
            assert_eq!(args.next().unwrap(), "--litetext-local-receipt");
            fs::write("candidate", env!("PROBE_VERSION"))?;
            if env::var_os("PROBE_FAIL").is_some() {
                return Err(io::Error::other("simulated failure before first frame"));
            }
            fs::write(ack, env!("PROBE_VERSION"))?;
            // Like the actual editor, stay alive until the helper commits.
            for _ in 0..500 {
                if fs::read_to_string("startup-result").is_ok_and(|s| s.contains("Updated to")) {
                    return fs::write("confirmed", env!("PROBE_VERSION"));
                }
                thread::sleep(Duration::from_millis(20));
            }
            Err(io::Error::other("no successful update result"))
        }
        Some("--litetext-print-version") => fs::write(args.next().unwrap(), env!("PROBE_VERSION")),
        None | Some("--litetext-window") => fs::write("reopened", env!("PROBE_VERSION")),
        _ => Err(io::Error::other("unexpected arguments")),
    }
}
