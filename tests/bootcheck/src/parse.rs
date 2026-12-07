// SPDX-License-Identifier: MPL-2.0
//! Pure parsers for the files and command output bootcheck reads.
//!
//! Kept free of I/O so the host `cargo test` run covers them.

/// One line of `/proc/self/mountinfo`, reduced to the fields bootcheck
/// uses. Format: proc_pid_mountinfo(5).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mount {
  /// Mount point, with the kernel's octal escapes (`\040`) left as is.
  pub point: String,

  /// Per-mount options (field 6), e.g. `ro,relatime`.
  pub options: String,

  /// Filesystem type, e.g. `erofs`.
  pub fstype: String,
}

impl Mount {
  /// True when the per-mount options include `ro`.
  pub fn is_read_only(&self) -> bool {
    self.options.split(',').any(|o| o == "ro")
  }
}

/// Parse one mountinfo line. Returns `None` for a malformed line.
///
/// Fields 1–6 are fixed, then zero or more optional fields, then a lone
/// `-`, then the filesystem type.
pub fn mountinfo_line(line: &str) -> Option<Mount> {
  let mut fields = line.split(' ');
  let point = fields.nth(4)?;
  let options = fields.next()?;
  let fstype = fields.find(|f| *f == "-").and_then(|_| fields.next())?;

  Some(Mount {
    point: point.to_owned(),
    options: options.to_owned(),
    fstype: fstype.to_owned(),
  })
}

/// The mount that is visible at `point`: the last one listed for it, since
/// later entries are mounted on top of earlier ones.
pub fn visible_mount(mountinfo: &str, point: &str) -> Option<Mount> {
  mountinfo
    .lines()
    .rev()
    .filter_map(mountinfo_line)
    .find(|m| m.point == point)
}

/// The value of `key` in an os-release(5) file, with one level of quotes
/// removed. Escapes inside quoted values are not interpreted; bootcheck
/// only reads simple values.
pub fn os_release_value<'a>(text: &'a str, key: &str) -> Option<&'a str> {
  text.lines().find_map(|line| {
    let (k, v) = line.trim().split_once('=')?;

    if k != key {
      return None;
    }

    Some(unquote(v))
  })
}

/// Strip one matching pair of `"` or `'` from `v`.
fn unquote(v: &str) -> &str {
  for q in ['"', '\''] {
    if let Some(inner) = v.strip_prefix(q).and_then(|s| s.strip_suffix(q)) {
      return inner;
    }
  }

  v
}

/// The unit a process runs in, from its `/proc/<pid>/cgroup` text: the
/// last component of the cgroup v2 (`0::`) path, if it names a unit.
pub fn own_unit(cgroup: &str) -> Option<&str> {
  let path = cgroup.lines().find_map(|l| l.strip_prefix("0::"))?;
  let unit = path.rsplit('/').next()?;
  let is_unit = [".service", ".scope"].iter().any(|s| unit.ends_with(s));

  is_unit.then_some(unit)
}

/// Units with a pending job, from `systemctl list-jobs --plain
/// --no-legend` output (`JOB UNIT TYPE STATE` per line).
pub fn job_units(list_jobs: &str) -> Vec<&str> {
  list_jobs
    .lines()
    .filter_map(|l| l.split_whitespace().nth(1))
    .collect()
}

/// Unit names from `systemctl list-units --plain --no-legend` output.
pub fn unit_names(list_units: &str) -> Vec<&str> {
  list_units
    .lines()
    .filter_map(|l| l.split_whitespace().next())
    .collect()
}

/// Seconds since boot, from `/proc/uptime` (`<uptime> <idle>`).
pub fn uptime_s(text: &str) -> Option<f64> {
  text.split_whitespace().next()?.parse().ok()
}

/// Number of non-empty lines in a package list.
pub fn package_count(text: &str) -> usize {
  text.lines().filter(|l| !l.trim().is_empty()).count()
}

/// How a directory listing differs from the expected set of names.
#[derive(Debug, Default, PartialEq, Eq)]
pub struct EntryDiff {
  /// Expected names that are absent, in expected order.
  pub missing: Vec<String>,

  /// Names present but not expected, sorted.
  pub unexpected: Vec<String>,
}

/// Compare the names `found` in a directory with the `expected` set.
pub fn diff_entries(found: &[String], expected: &[&str]) -> EntryDiff {
  let missing = expected
    .iter()
    .filter(|e| !found.iter().any(|f| f == *e))
    .map(|e| (*e).to_owned())
    .collect();
  let mut unexpected: Vec<String> = found
    .iter()
    .filter(|f| !expected.contains(&f.as_str()))
    .cloned()
    .collect();

  unexpected.sort();

  EntryDiff {
    missing,
    unexpected,
  }
}

#[cfg(test)]
mod tests {
  //! Parser tests against real-world samples.

  use super::*;

  /// A mountinfo excerpt from an erofs-root system with `/var` on tmpfs.
  const MOUNTINFO: &str = "\
23 1 259:2 / / ro,relatime shared:1 - erofs /dev/vda2 ro,user_xattr,acl
24 23 0:22 / /sys rw,nosuid,nodev,noexec,relatime shared:2 - sysfs sysfs rw
31 23 0:27 / /var rw,nosuid,nodev shared:9 - tmpfs tmpfs rw,mode=755
40 23 0:30 / /mnt\\040x rw master:3 - ext4 /dev/vdb1 rw
";

  /// The root mount is parsed, including its optional fields.
  #[test]
  fn root_mount() {
    let m = visible_mount(MOUNTINFO, "/").unwrap();

    assert_eq!(m.fstype, "erofs");
    assert!(m.is_read_only());
  }

  /// A line with no optional fields still finds the type after `-`.
  #[test]
  fn no_optional_fields() {
    let m = mountinfo_line("1 0 8:1 / /boot rw - vfat /dev/sda1 rw").unwrap();

    assert_eq!(m.fstype, "vfat");
    assert!(!m.is_read_only());
  }

  /// A later mount on the same point hides the earlier one.
  #[test]
  fn overmount_wins() {
    let text = format!("{MOUNTINFO}50 23 0:40 / / rw - overlay overlay rw\n");
    let m = visible_mount(&text, "/").unwrap();

    assert_eq!(m.fstype, "overlay");
    assert!(!m.is_read_only());
  }

  /// `ro` must be a whole option, not a prefix of another.
  #[test]
  fn ro_is_a_whole_option() {
    let m =
      mountinfo_line("1 0 8:1 / / rootcontext=x - ext4 /dev/sda1 rw").unwrap();

    assert!(!m.is_read_only());
  }

  /// Truncated lines are rejected.
  #[test]
  fn malformed_mountinfo() {
    assert_eq!(mountinfo_line("1 0 8:1 / /"), None);
    assert_eq!(mountinfo_line("1 0 8:1 / / rw shared:1"), None);
  }

  /// Quoted, unquoted and absent os-release keys.
  #[test]
  fn os_release() {
    let text = "NAME=\"bnix\"\nID=bnix\nPRETTY_NAME='bnix 0'\n";

    assert_eq!(os_release_value(text, "ID"), Some("bnix"));
    assert_eq!(os_release_value(text, "NAME"), Some("bnix"));
    assert_eq!(os_release_value(text, "PRETTY_NAME"), Some("bnix 0"));
    assert_eq!(os_release_value(text, "ID_LIKE"), None);
  }

  /// `ID_LIKE=` must not be read as `ID=`.
  #[test]
  fn os_release_key_is_exact() {
    assert_eq!(os_release_value("ID_LIKE=arch\n", "ID"), None);
  }

  /// The service's unit name comes from the cgroup v2 line.
  #[test]
  fn unit_from_cgroup() {
    let cg = "0::/system.slice/bnix-bootcheck.service\n";

    assert_eq!(own_unit(cg), Some("bnix-bootcheck.service"));
    assert_eq!(own_unit("0::/\n"), None);
    assert_eq!(own_unit("1:name=systemd:/x\n"), None);
  }

  /// Job and unit listings yield the unit column.
  #[test]
  fn listings() {
    let jobs = "112 bnix-bootcheck.service start running\n\
                130 systemd-update-utmp-runlevel.service start waiting\n";
    let units = "foo.service loaded failed failed Foo\n";

    assert_eq!(
      job_units(jobs),
      [
        "bnix-bootcheck.service",
        "systemd-update-utmp-runlevel.service"
      ]
    );
    assert_eq!(unit_names(units), ["foo.service"]);
    assert!(unit_names("").is_empty());
  }

  /// Entry diffs report what is missing and what is extra.
  #[test]
  fn entry_diff() {
    let found: Vec<String> =
      ["usr", "opt", "etc", "srv"].map(String::from).into();
    let diff = diff_entries(&found, &["etc", "usr", "home"]);

    assert_eq!(diff.missing, ["home"]);
    assert_eq!(diff.unexpected, ["opt", "srv"]);
    assert_eq!(diff_entries(&found[..1], &["usr"]), EntryDiff::default());
  }

  /// Uptime and package counts.
  #[test]
  fn numbers() {
    assert_eq!(uptime_s("3.52 10.10\n"), Some(3.52));
    assert_eq!(uptime_s(""), None);
    assert_eq!(package_count("a 1\nb 2\n\n"), 2);
  }
}
