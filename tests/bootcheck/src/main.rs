// SPDX-License-Identifier: MPL-2.0
//! bootcheck: the in-guest half of the M1 boot test.
//!
//! The test image runs it once the system is up (`bnix-bootcheck.service`,
//! ordered after `multi-user.target`). It prints one line per check to
//! stdout, which the unit sends to the serial console, then exactly one
//! final line: `BNIX-BOOT-OK` if every check passed, `BNIX-BOOT-FAIL`
//! otherwise. The host harness (`tests/boot/run.sh`) looks for that line.
//!
//! Exit status: 0 when every check passed, 1 otherwise.

mod parse;

use std::ffi::OsStr;
use std::fs::{self, OpenOptions};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::process::{Command, ExitCode};
use std::thread;
use std::time::{Duration, Instant};

/// Where the image installs bootcheck. Check 7 compares against it.
const INSTALL_PATH: &str = "/System/Library/Tests/bootcheck";

/// The base's package list, `name version` per line, written by the image
/// build (`image/mkosi.postinst`).
const PACKAGES_PATH: &str = "/System/Library/Base/packages";

/// Directories the M1 layout requires. `/bin` and `/lib` may be the base's
/// usr-merge symlinks; `Path::is_dir` follows them.
const LAYOUT: &[&str] = &[
  "/System",
  "/System/Library",
  "/System/Library/Services",
  "/System/Applications",
  "/Applications",
  "/Library",
  "/Users",
  "/Volumes",
  "/usr",
  "/bin",
  "/lib",
  "/etc",
];

/// Everything allowed at `/`, and nothing else (docs/decisions.md, D22):
/// the bnix tree, the base's Unix tree and usr-merge links, API mount
/// points, `/boot` for the ESP, and the `/home` and `/mnt` compatibility
/// links.
const ROOT_ENTRIES: &[&str] = &[
  "Applications",
  "Library",
  "System",
  "Users",
  "Volumes",
  "bin",
  "boot",
  "dev",
  "etc",
  "home",
  "lib",
  "lib64",
  "mnt",
  "proc",
  "root",
  "run",
  "sbin",
  "sys",
  "tmp",
  "usr",
  "var",
];

/// Compatibility symlinks at `/` and their exact targets.
const ROOT_LINKS: &[(&str, &str)] = &[("/home", "Users"), ("/mnt", "Volumes")];

/// `PATH` to search when the environment has none: systemd's default for
/// services (systemd.exec(5), "Environment Variables Set or Propagated by
/// the Service Manager").
const DEFAULT_PATH: &str =
  "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin";

/// How long to wait for systemd's job queue to drain before checking for
/// failed units.
const SETTLE_TIMEOUT: Duration = Duration::from_secs(60);

/// Poll interval while waiting for the job queue.
const SETTLE_POLL: Duration = Duration::from_millis(100);

/// A check's verdict: `Ok` with a detail on pass, `Err` with the reason on
/// failure.
type Verdict = Result<String, String>;

/// One named check.
#[derive(Debug)]
struct Check {
  /// Short name, printed in the result line.
  name: &'static str,

  /// Runs the check.
  run: fn() -> Verdict,
}

/// The checks, in the order M1 lists them.
const CHECKS: &[Check] = &[
  Check {
    name: "root-erofs-ro",
    run: check_root,
  },
  Check {
    name: "system-erofs",
    run: check_system_write,
  },
  Check {
    name: "layout",
    run: check_layout,
  },
  Check {
    name: "root-entries",
    run: check_root_entries,
  },
  Check {
    name: "no-pacman",
    run: check_no_pacman,
  },
  Check {
    name: "os-release",
    run: check_os_release,
  },
  Check {
    name: "no-failed-units",
    run: check_failed_units,
  },
  Check {
    name: "install-path",
    run: check_install_path,
  },
];

/// Run every check, print the record lines and the verdict.
fn main() -> ExitCode {
  let mut failed = 0;

  for check in CHECKS {
    match (check.run)() {
      Ok(detail) => println!("bootcheck: PASS {}: {detail}", check.name),
      Err(why) => {
        println!("bootcheck: FAIL {}: {why}", check.name);

        failed += 1;
      }
    }
  }

  print_record();

  if failed == 0 {
    println!("BNIX-BOOT-OK");

    return ExitCode::SUCCESS;
  }

  println!("bootcheck: {failed} of {} checks failed", CHECKS.len());
  println!("BNIX-BOOT-FAIL");

  ExitCode::FAILURE
}

/// Print the facts M1 records: kernel version, time since kernel start and
/// the base package count. These never fail the run.
fn print_record() {
  let kernel = read_trimmed("/proc/sys/kernel/osrelease");
  let uptime = fs::read_to_string("/proc/uptime")
    .ok()
    .and_then(|t| parse::uptime_s(&t));
  let packages = fs::read_to_string(PACKAGES_PATH)
    .map(|t| parse::package_count(&t).to_string());

  println!(
    "bootcheck: kernel {}",
    kernel.as_deref().unwrap_or("unknown")
  );

  match uptime {
    Some(s) => println!("bootcheck: time-since-kernel-start {s:.2} s"),
    None => println!("bootcheck: time-since-kernel-start unknown"),
  }

  match packages {
    Ok(n) => println!("bootcheck: packages {n}"),
    Err(e) => println!("bootcheck: packages unknown ({PACKAGES_PATH}: {e})"),
  }
}

/// Check 1: `/` is erofs and mounted read-only.
fn check_root() -> Verdict {
  let text = fs::read_to_string("/proc/self/mountinfo")
    .map_err(|e| format!("/proc/self/mountinfo: {e}"))?;
  let root = parse::visible_mount(&text, "/")
    .ok_or("no mount for / in /proc/self/mountinfo")?;

  if root.fstype != "erofs" {
    return Err(format!("/ is {}, want erofs", root.fstype));
  }

  if !root.is_read_only() {
    return Err(format!("/ is erofs but mounted {}", root.options));
  }

  Ok(format!("/ is erofs, {}", root.options))
}

/// Check 2: creating a file under `/System` fails with `EROFS`.
fn check_system_write() -> Verdict {
  let probe = Path::new("/System/.bootcheck-probe");
  let result = OpenOptions::new().write(true).create_new(true).open(probe);

  match result {
    Err(e) if e.kind() == ErrorKind::ReadOnlyFilesystem => {
      Ok(format!("create {} failed with EROFS", probe.display()))
    }
    Err(e) => Err(format!(
      "create {} failed, but not EROFS: {e}",
      probe.display()
    )),
    Ok(_) => {
      let _ = fs::remove_file(probe);

      Err(format!("created {}; /System is writable", probe.display()))
    }
  }
}

/// Check 3: every directory in [`LAYOUT`] exists.
fn check_layout() -> Verdict {
  let missing: Vec<&str> = LAYOUT
    .iter()
    .copied()
    .filter(|d| !Path::new(d).is_dir())
    .collect();

  if !missing.is_empty() {
    return Err(format!("missing: {}", missing.join(" ")));
  }

  Ok(format!("{} directories present", LAYOUT.len()))
}

/// Check 3b: `/` holds exactly [`ROOT_ENTRIES`], and the links in
/// [`ROOT_LINKS`] point where they should.
fn check_root_entries() -> Verdict {
  let found: Vec<String> = fs::read_dir("/")
    .map_err(|e| format!("/: {e}"))?
    .filter_map(|e| e.ok())
    .map(|e| e.file_name().to_string_lossy().into_owned())
    .collect();
  let diff = parse::diff_entries(&found, ROOT_ENTRIES);
  let mut problems = Vec::new();

  if !diff.missing.is_empty() {
    problems.push(format!("missing: {}", diff.missing.join(" ")));
  }

  if !diff.unexpected.is_empty() {
    problems.push(format!("unexpected: {}", diff.unexpected.join(" ")));
  }

  for (link, target) in ROOT_LINKS {
    match fs::read_link(link) {
      Ok(t) if t == Path::new(target) => {}
      Ok(t) => {
        problems.push(format!("{link} -> {}, want {target}", t.display()))
      }
      Err(e) => problems.push(format!("{link} is not a symlink: {e}")),
    }
  }

  if !problems.is_empty() {
    return Err(problems.join("; "));
  }

  Ok(format!("{} entries as expected", ROOT_ENTRIES.len()))
}

/// Check 4: no `pacman` in any `PATH` directory.
fn check_no_pacman() -> Verdict {
  let path = std::env::var_os("PATH");
  let path = path.as_deref().unwrap_or(OsStr::new(DEFAULT_PATH));
  let found: Vec<PathBuf> = std::env::split_paths(path)
    .map(|d| d.join("pacman"))
    .filter(|p| p.exists())
    .collect();

  if let Some(p) = found.first() {
    return Err(format!("found {}", p.display()));
  }

  Ok(format!("not in {}", path.to_string_lossy()))
}

/// Check 5: `/etc/os-release` says `ID=bnix`.
fn check_os_release() -> Verdict {
  let text = fs::read_to_string("/etc/os-release")
    .map_err(|e| format!("/etc/os-release: {e}"))?;

  match parse::os_release_value(&text, "ID") {
    Some("bnix") => Ok("ID=bnix".to_owned()),
    Some(other) => Err(format!("ID={other}, want bnix")),
    None => Err("no ID= line".to_owned()),
  }
}

/// Check 6: systemd reports no failed units, once every job other than our
/// own has finished.
fn check_failed_units() -> Verdict {
  let waited = settle()?;
  let out = systemctl(&["list-units", "--state=failed"])?;
  let failed = parse::unit_names(&out);

  if !failed.is_empty() {
    return Err(format!("failed: {}", failed.join(" ")));
  }

  Ok(format!("none (job queue settled after {waited:.1?})"))
}

/// Wait until systemd's job queue holds nothing but our own unit's job.
/// Returns how long that took.
fn settle() -> Result<Duration, String> {
  let cgroup = fs::read_to_string("/proc/self/cgroup").unwrap_or_default();
  let own = parse::own_unit(&cgroup);
  let start = Instant::now();

  loop {
    let jobs = systemctl(&["list-jobs"])?;
    let others: Vec<&str> = parse::job_units(&jobs)
      .into_iter()
      .filter(|u| Some(*u) != own)
      .collect();

    if others.is_empty() {
      return Ok(start.elapsed());
    }

    if start.elapsed() > SETTLE_TIMEOUT {
      return Err(format!(
        "jobs still pending after {}s: {}",
        SETTLE_TIMEOUT.as_secs(),
        others.join(" ")
      ));
    }

    thread::sleep(SETTLE_POLL);
  }
}

/// Run `systemctl <args> --plain --no-legend --no-pager` and return its
/// stdout.
fn systemctl(args: &[&str]) -> Result<String, String> {
  let out = Command::new("systemctl")
    .args(args)
    .args(["--plain", "--no-legend", "--no-pager"])
    .output()
    .map_err(|e| format!("systemctl: {e}"))?;

  if !out.status.success() {
    let stderr = String::from_utf8_lossy(&out.stderr);

    return Err(format!("systemctl {}: {}", args.join(" "), stderr.trim()));
  }

  Ok(String::from_utf8_lossy(&out.stdout).into_owned())
}

/// Check 7: this binary runs from [`INSTALL_PATH`].
fn check_install_path() -> Verdict {
  let exe =
    std::env::current_exe().map_err(|e| format!("/proc/self/exe: {e}"))?;

  if exe != Path::new(INSTALL_PATH) {
    return Err(format!("running from {}", exe.display()));
  }

  Ok(format!("running from {INSTALL_PATH}"))
}

/// Read a file and trim trailing whitespace; `None` if it can't be read.
fn read_trimmed(path: &str) -> Option<String> {
  fs::read_to_string(path)
    .ok()
    .map(|s| s.trim_end().to_owned())
}
