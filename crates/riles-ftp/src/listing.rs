//! Folder listings: `MLSD`, and `LIST` in its Unix and DOS forms.

use std::time::{Duration, SystemTime, UNIX_EPOCH};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryKind {
    File,
    Folder,
    /// A symbolic link. It is never followed.
    Link,
}

/// One item of a remote folder.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RemoteEntry {
    pub name: String,
    pub kind: EntryKind,
    /// 0 for folders.
    pub size: u64,
    /// UTC when from `MLSD`; `LIST` dates have no time zone and are read as UTC.
    pub modified: Option<SystemTime>,
}

/// Seconds since 1970 of a calendar date (proleptic Gregorian).
fn timestamp(year: i64, month: i64, day: i64, hour: i64, minute: i64, second: i64) -> Option<i64> {
    if !(1970..=9999).contains(&year)
        || !(1..=12).contains(&month)
        || !(1..=31).contains(&day)
        || !(0..24).contains(&hour)
        || !(0..60).contains(&minute)
        || !(0..61).contains(&second)
    {
        return None;
    }
    let year = if month <= 2 { year - 1 } else { year };
    let of_era = year.rem_euclid(400);
    let of_year = (153 * ((month + 9) % 12) + 2) / 5 + day - 1;
    let days = year.div_euclid(400) * 146_097 + of_era * 365 + of_era / 4 - of_era / 100 + of_year
        - 719_468;
    Some(days * 86_400 + hour * 3600 + minute * 60 + second)
}

fn system_time(seconds: i64) -> Option<SystemTime> {
    UNIX_EPOCH.checked_add(Duration::from_secs(u64::try_from(seconds).ok()?))
}

fn number(text: &str, range: std::ops::Range<usize>) -> Option<i64> {
    text.get(range)?.parse().ok()
}

fn mlsd_time(value: &str) -> Option<SystemTime> {
    system_time(timestamp(
        number(value, 0..4)?,
        number(value, 4..6)?,
        number(value, 6..8)?,
        number(value, 8..10)?,
        number(value, 10..12)?,
        number(value, 12..14)?,
    )?)
}

/// `type=file;size=3;modify=20240101120000; name`
pub(crate) fn mlsd_line(line: &str) -> Option<RemoteEntry> {
    let (facts, name) = line.split_once(' ')?;
    let mut kind = None;
    let mut size = 0;
    let mut modified = None;
    for fact in facts.split(';') {
        let Some((key, value)) = fact.split_once('=') else {
            continue;
        };
        match key.to_ascii_lowercase().as_str() {
            "type" => {
                let value = value.to_ascii_lowercase();
                kind = match value.as_str() {
                    "file" => Some(EntryKind::File),
                    "dir" => Some(EntryKind::Folder),
                    v if v.contains("slink") || v.contains("symlink") => Some(EntryKind::Link),
                    // "cdir", "pdir" and special files.
                    _ => None,
                };
            }
            "size" => size = value.parse().unwrap_or(0),
            "modify" => modified = mlsd_time(value),
            _ => {}
        }
    }
    let kind = kind?;
    Some(RemoteEntry {
        name: name.to_owned(),
        kind,
        size: if kind == EntryKind::File { size } else { 0 },
        modified,
    })
}

/// The next space separated field and what follows it.
fn field(text: &str) -> Option<(&str, &str)> {
    let text = text.trim_start_matches(' ');
    let end = text.find(' ')?;
    Some(text.split_at(end))
}

fn month(text: &str) -> Option<i64> {
    const MONTHS: [&str; 12] = [
        "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
    ];
    let index = MONTHS.iter().position(|m| text.eq_ignore_ascii_case(m))?;
    i64::try_from(index + 1).ok()
}

/// `-rw-r--r-- 1 owner group 3 Jan  1 12:00 name`, the group being optional.
fn unix_line(line: &str, now: SystemTime) -> Option<RemoteEntry> {
    let kind = match line.bytes().next()? {
        b'-' => EntryKind::File,
        b'd' => EntryKind::Folder,
        b'l' => EntryKind::Link,
        _ => return None,
    };
    let mut rest = line;
    let mut previous = "";
    // Find "size month day time-or-year"; what precedes it varies between servers.
    for _ in 0..8 {
        let (current, after) = field(rest)?;
        rest = after;
        if let (Ok(size), Some(month)) = (previous.parse::<u64>(), month(current)) {
            let (day, after) = field(rest)?;
            let (clock, after) = field(after)?;
            let day = day.parse().ok()?;
            let today = now.duration_since(UNIX_EPOCH).ok()?.as_secs() as i64;
            let modified = match clock.split_once(':') {
                // Without a year, the latest such date that is not in the future.
                Some((hour, minute)) => {
                    let (hour, minute) = (hour.parse().ok()?, minute.parse().ok()?);
                    let this_year = 1970 + today / 31_556_952;
                    [this_year + 1, this_year, this_year - 1]
                        .into_iter()
                        .filter_map(|y| timestamp(y, month, day, hour, minute, 0))
                        .find(|&t| t <= today + 86_400)
                }
                None => timestamp(clock.parse().ok()?, month, day, 0, 0, 0),
            };
            // Exactly one space separates the date from the name, which may start with more.
            let mut name = after.strip_prefix(' ')?;
            if kind == EntryKind::Link {
                name = name.split_once(" -> ").map_or(name, |(name, _)| name);
            }
            return Some(RemoteEntry {
                name: name.to_owned(),
                kind,
                size: if kind == EntryKind::File { size } else { 0 },
                modified: modified.and_then(system_time),
            });
        }
        previous = current;
    }
    None
}

/// `01-31-24  03:04PM       <DIR>          name`
fn dos_line(line: &str) -> Option<RemoteEntry> {
    let (date, rest) = field(line)?;
    let (clock, rest) = field(rest)?;
    let (size, name) = field(rest)?;
    let mut date = date.split(['-', '/']).map(|p| p.parse::<i64>().ok());
    let (month, day, mut year) = (date.next()??, date.next()??, date.next()??);
    if year < 100 {
        year += if year < 70 { 2000 } else { 1900 };
    }
    let upper = clock.to_ascii_uppercase();
    let (time, shift) = match (upper.strip_suffix("AM"), upper.strip_suffix("PM")) {
        (Some(time), _) => (time, Some(0)),
        (_, Some(time)) => (time, Some(12)),
        _ => (upper.as_str(), None),
    };
    let (hour, minute) = time.split_once(':')?;
    let mut hour: i64 = hour.parse().ok()?;
    if let Some(shift) = shift {
        hour = hour % 12 + shift;
    }
    let (kind, size) = if size == "<DIR>" {
        (EntryKind::Folder, 0)
    } else {
        (EntryKind::File, size.parse().ok()?)
    };
    Some(RemoteEntry {
        name: name.trim_start_matches(' ').to_owned(),
        kind,
        size,
        modified: timestamp(year, month, day, hour, minute.parse().ok()?, 0).and_then(system_time),
    })
}

/// One line of `LIST`; `None` for headers such as "total 4".
pub(crate) fn list_line(line: &str, now: SystemTime) -> Option<RemoteEntry> {
    unix_line(line, now).or_else(|| dos_line(line))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(seconds: u64) -> Option<SystemTime> {
        Some(UNIX_EPOCH + Duration::from_secs(seconds))
    }

    #[test]
    fn mlsd() {
        let entry = mlsd_line("Type=file;Size=12;Modify=20240229000000.5; a b.txt").unwrap();
        assert_eq!((entry.name.as_str(), entry.size), ("a b.txt", 12));
        assert_eq!(entry.modified, at(1_709_164_800));
        assert!(mlsd_line("type=cdir; .").is_none());
    }

    #[test]
    fn unix_and_dos() {
        let now = UNIX_EPOCH + Duration::from_secs(1_709_300_000);
        let entry = list_line("-rw-r--r--   1 u g  5 Dec 31 23:59  spaced", now).unwrap();
        assert_eq!((entry.name.as_str(), entry.size), (" spaced", 5));
        // December is still ahead, so it was last year's.
        assert_eq!(entry.modified, at(1_704_067_140));
        let entry = list_line("drwxr-xr-x 2 0 4096 Jan 1 2000 dir", now).unwrap();
        assert_eq!(
            (entry.kind, entry.name.as_str()),
            (EntryKind::Folder, "dir")
        );
        let entry = list_line("lrwxrwxrwx 1 u g 3 Jan 1 2000 l -> /etc", now).unwrap();
        assert_eq!((entry.kind, entry.name.as_str()), (EntryKind::Link, "l"));
        let entry = list_line("02-29-24  12:00AM       <DIR>          My Folder", now).unwrap();
        assert_eq!(
            (entry.kind, entry.name.as_str()),
            (EntryKind::Folder, "My Folder")
        );
        assert_eq!(entry.modified, at(1_709_164_800));
        assert!(list_line("total 8", now).is_none());
    }
}
