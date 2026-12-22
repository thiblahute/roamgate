//! Release versions compared as semver orders them: numeric parts as
//! numbers of any length, a prerelease before its release, prerelease
//! identifiers numeric before alphanumeric; build metadata ignored. Shared
//! by `roamgate update` and the herdr-core version checks.

use std::cmp::Ordering;

struct ParsedVersion {
    core: Vec<String>,
    prerelease: Option<Vec<String>>,
}

fn parsed_version(value: &str) -> Option<ParsedVersion> {
    let re = regex::Regex::new(
        r"^(\d+(?:\.\d+)*)(?:-([0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*))?(?:\+[0-9A-Za-z-]+(?:\.[0-9A-Za-z-]+)*)?$",
    )
    .unwrap();
    let captures = re.captures(value)?;
    Some(ParsedVersion {
        core: captures[1].split('.').map(str::to_owned).collect(),
        prerelease: captures
            .get(2)
            .map(|pre| pre.as_str().split('.').map(str::to_owned).collect()),
    })
}

/// Compares two decimal strings of any length as numbers.
fn compare_digits(a: &str, b: &str) -> Ordering {
    let a = a.trim_start_matches('0');
    let b = b.trim_start_matches('0');
    a.len().cmp(&b.len()).then_with(|| a.cmp(b))
}

/// How `a` orders against `b`; Err when either is not a version.
pub fn compare_version(a: &str, b: &str) -> Result<Ordering, String> {
    let (Some(pa), Some(pb)) = (parsed_version(a), parsed_version(b)) else {
        return Err("invalid update version".into());
    };
    for index in 0..pa.core.len().max(pb.core.len()) {
        let va = pa.core.get(index).map(String::as_str).unwrap_or("0");
        let vb = pb.core.get(index).map(String::as_str).unwrap_or("0");
        let order = compare_digits(va, vb);
        if order != Ordering::Equal {
            return Ok(order);
        }
    }
    let (Some(ra), Some(rb)) = (&pa.prerelease, &pb.prerelease) else {
        return Ok(match (&pa.prerelease, &pb.prerelease) {
            (None, None) => Ordering::Equal,
            (None, Some(_)) => Ordering::Greater,
            _ => Ordering::Less,
        });
    };
    for index in 0..ra.len().max(rb.len()) {
        let (Some(va), Some(vb)) = (ra.get(index), rb.get(index)) else {
            return Ok(if ra.get(index).is_none() {
                Ordering::Less
            } else {
                Ordering::Greater
            });
        };
        if va == vb {
            continue;
        }
        let numeric = |text: &str| text.bytes().all(|byte| byte.is_ascii_digit());
        return Ok(match (numeric(va), numeric(vb)) {
            (true, true) => compare_digits(va, vb),
            (true, false) => Ordering::Less,
            (false, true) => Ordering::Greater,
            (false, false) => va.as_str().cmp(vb.as_str()),
        });
    }
    Ok(Ordering::Equal)
}

/// Whether `value` is a version [`compare_version`] reads.
pub fn is_version(value: &str) -> bool {
    parsed_version(value).is_some()
}
