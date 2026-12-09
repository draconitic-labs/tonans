//! Instants, site timezones, and the text forms Tonans reads and writes for them.
//!
//! Time arithmetic runs on `jiff`, and timezone rules come from the copy of the IANA
//! time zone database bundled into the binary, never the host's. A host database moves
//! with operating-system updates, and the same inputs must give the same local clock,
//! and so the same monthly demand buckets, on every machine.
//!
//! The text forms are the ones Tonans wrote and accepted when it was built on
//! `chrono`, so messages, exports and saved projects read the same as before:
//!
//! * [`rfc3339`] and [`rfc3339_in`] write an instant as messages and exports show it,
//!   `2024-11-03T05:30:00+00:00`.
//! * [`serde_utc`] stores an instant in a project or a result as
//!   `2024-11-03T05:30:00Z`, and reads back only RFC 3339.
//! * [`parse_rfc3339`] and [`parse_local`] accept the timestamp strings the importer
//!   has always accepted, and nothing else.
//!
//! Fractional seconds, when an instant has any, are written in groups of three digits.

use std::fmt::Write as _;
use std::sync::LazyLock;

use jiff::civil;
use jiff::tz::{AmbiguousOffset, Offset, TimeZoneDatabase};

pub use jiff::civil::DateTime as LocalDateTime;
pub use jiff::tz::TimeZone;
pub use jiff::{SignedDuration, Timestamp};

static DATABASE: LazyLock<TimeZoneDatabase> = LazyLock::new(TimeZoneDatabase::bundled);

/// The IANA zone called exactly `name`, from the bundled database.
///
/// The database's own lookup ignores ASCII case; this one does not, so a project
/// spells its zone one way. `Factory` is refused: it is the database's placeholder for
/// "local time unknown", not a place.
#[must_use]
pub fn zone(name: &str) -> Option<TimeZone> {
    if name == "Factory" {
        return None;
    }
    let zone = DATABASE.get(name).ok()?;
    (!zone.is_unknown() && zone.iana_name() == Some(name)).then_some(zone)
}

/// The IANA name of a zone that [`zone`] returned.
#[must_use]
pub fn zone_name(zone: &TimeZone) -> &str {
    zone.iana_name().unwrap_or("UTC")
}

/// What a local clock reading means in a zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LocalInstant {
    /// The reading happens once.
    Single(Timestamp),
    /// The reading happens twice, at the first instant and again at the second,
    /// because the clock is set back.
    Twice(Timestamp, Timestamp),
    /// The clock skips the reading.
    Never,
}

/// Look up a local clock reading in `zone`.
#[must_use]
pub fn local_instant(zone: &TimeZone, local: LocalDateTime) -> LocalInstant {
    let at = |offset: Offset| offset.to_timestamp(local).ok();
    match zone.to_ambiguous_timestamp(local).offset() {
        AmbiguousOffset::Unambiguous { offset } => {
            at(offset).map_or(LocalInstant::Never, LocalInstant::Single)
        }
        AmbiguousOffset::Fold { before, after } => match (at(before), at(after)) {
            (Some(earlier), Some(later)) => LocalInstant::Twice(earlier, later),
            _ => LocalInstant::Never,
        },
        AmbiguousOffset::Gap { .. } => LocalInstant::Never,
    }
}

/// `instant` in UTC as RFC 3339 with a `+00:00` offset.
#[must_use]
pub fn rfc3339(instant: Timestamp) -> String {
    write_rfc3339(instant, Offset::UTC, false)
}

/// `instant` on the local clock of `zone`, as RFC 3339 with that clock's offset.
#[must_use]
pub fn rfc3339_in(instant: Timestamp, zone: &TimeZone) -> String {
    write_rfc3339(instant, zone.to_offset(instant), false)
}

/// A local clock reading as `2024-11-03 01:30:00`.
#[must_use]
pub fn local_text(local: LocalDateTime) -> String {
    let mut out = String::with_capacity(29);
    write_date_time(&mut out, local, ' ');
    out
}

fn write_rfc3339(instant: Timestamp, offset: Offset, use_z: bool) -> String {
    let mut out = String::with_capacity(35);
    write_date_time(&mut out, offset.to_datetime(instant), 'T');
    let seconds = offset.seconds();
    if use_z && seconds == 0 {
        out.push('Z');
    } else {
        // An offset with seconds, which only local mean time has, rounds to the minute.
        let sign = if seconds < 0 { '-' } else { '+' };
        let minutes = (seconds.abs() + 30) / 60;
        let _ = write!(out, "{sign}{:02}:{:02}", minutes / 60, minutes % 60);
    }
    out
}

fn write_date_time(out: &mut String, local: LocalDateTime, separator: char) {
    let year = local.year();
    let _ = if (0..=9999).contains(&year) {
        write!(out, "{year:04}")
    } else {
        write!(out, "{year:+05}")
    };
    let _ = write!(
        out,
        "-{:02}-{:02}{separator}{:02}:{:02}:{:02}",
        local.month(),
        local.day(),
        local.hour(),
        local.minute(),
        local.second()
    );
    let nano = local.subsec_nanosecond();
    let _ = if nano == 0 {
        Ok(())
    } else if nano % 1_000_000 == 0 {
        write!(out, ".{:03}", nano / 1_000_000)
    } else if nano % 1_000 == 0 {
        write!(out, ".{:06}", nano / 1_000)
    } else {
        write!(out, ".{nano:09}")
    };
}

/// Parse an RFC 3339 timestamp that carries its own offset.
///
/// The grammar is RFC 3339's, with what Tonans has always allowed besides: `T`, `t` or
/// a space between date and time, `z` for `Z`, a Unicode minus sign in the offset, and
/// any number of fractional digits, of which the first nine count. A leap second
/// (`:60`) is refused: an instant here has no room for one.
#[must_use]
pub fn parse_rfc3339(raw: &str) -> Option<Timestamp> {
    let bytes = raw.as_bytes();
    if bytes.len() < 19 {
        return None;
    }
    let digit = |index: usize| {
        let byte = bytes[index];
        byte.is_ascii_digit().then(|| i32::from(byte - b'0'))
    };
    let pair = |index: usize| Some(digit(index)? * 10 + digit(index + 1)?);
    let year = pair(0)? * 100 + pair(2)?;
    if bytes[4] != b'-' || bytes[7] != b'-' || bytes[13] != b':' || bytes[16] != b':' {
        return None;
    }
    if !matches!(bytes[10], b'T' | b't' | b' ') {
        return None;
    }
    let (month, day) = (pair(5)?, pair(8)?);
    let (hour, minute, second) = (pair(11)?, pair(14)?, pair(17)?);

    let mut rest = &raw[19..];
    let mut nanosecond = 0;
    if let Some(fraction) = rest.strip_prefix('.') {
        let digits = fraction.bytes().take_while(u8::is_ascii_digit).count();
        if digits == 0 {
            return None;
        }
        for (place, byte) in fraction.bytes().take(digits.min(9)).enumerate() {
            nanosecond += i32::from(byte - b'0') * 10_i32.pow(8 - place as u32);
        }
        rest = &fraction[digits..];
    }

    let offset_seconds = if let Some(after) = rest.strip_prefix(['Z', 'z']) {
        rest = after;
        0
    } else {
        let (negative, after) = if let Some(after) = rest.strip_prefix('+') {
            (false, after)
        } else if let Some(after) = rest.strip_prefix(['-', '\u{2212}']) {
            (true, after)
        } else {
            return None;
        };
        let offset = after.as_bytes();
        if offset.len() < 5
            || offset[2] != b':'
            || !offset[..5]
                .iter()
                .enumerate()
                .all(|(i, b)| i == 2 || b.is_ascii_digit())
        {
            return None;
        }
        let hours = i32::from(offset[0] - b'0') * 10 + i32::from(offset[1] - b'0');
        let minutes = i32::from(offset[3] - b'0') * 10 + i32::from(offset[4] - b'0');
        if hours > 23 || minutes > 59 {
            return None;
        }
        rest = &after[5..];
        let seconds = hours * 3600 + minutes * 60;
        if negative {
            -seconds
        } else {
            seconds
        }
    };
    if !rest.is_empty() {
        return None;
    }

    let local = local_date_time(year, month, day, hour, minute, second, nanosecond)?;
    Offset::from_seconds(offset_seconds)
        .ok()?
        .to_timestamp(local)
        .ok()
}

/// Parse a local clock reading against a `strftime` pattern made of `%Y`, `%m`, `%d`,
/// `%H`, `%M`, `%S`, spaces and literal characters.
///
/// Each number may follow whitespace and may drop its leading zeros, a space in the
/// pattern matches any run of whitespace, and a year may carry a sign. That is how
/// Tonans has always read naive timestamps. A leap second (`:60`) is refused.
#[must_use]
pub fn parse_local(raw: &str, pattern: &str) -> Option<LocalDateTime> {
    let mut fields = [None, None, None, None, None, Some(0)]; // Y m d H M S
    let mut rest = raw;
    let mut pattern = pattern.chars();
    while let Some(expected) = pattern.next() {
        if expected == '%' {
            let (slot, width) = match pattern.next()? {
                'Y' => (0, 4),
                'm' => (1, 2),
                'd' => (2, 2),
                'H' => (3, 2),
                'M' => (4, 2),
                'S' => (5, 2),
                _ => return None,
            };
            rest = rest.trim_start();
            let (negative, width) = match rest.as_bytes().first() {
                Some(sign @ (b'-' | b'+')) if slot == 0 => {
                    let negative = *sign == b'-';
                    rest = &rest[1..];
                    (negative, usize::MAX)
                }
                _ => (false, width),
            };
            let digits = rest
                .bytes()
                .take(width)
                .take_while(u8::is_ascii_digit)
                .count();
            if digits == 0 {
                return None;
            }
            let value: i32 = rest[..digits].parse().ok()?;
            fields[slot] = Some(if negative { -value } else { value });
            rest = &rest[digits..];
        } else if expected.is_whitespace() {
            rest = rest.trim_start();
        } else {
            rest = rest.strip_prefix(expected)?;
        }
    }
    if !rest.is_empty() {
        return None;
    }
    let [year, month, day, hour, minute, second] = fields;
    local_date_time(year?, month?, day?, hour?, minute?, second?, 0)
}

fn local_date_time(
    year: i32,
    month: i32,
    day: i32,
    hour: i32,
    minute: i32,
    second: i32,
    nanosecond: i32,
) -> Option<LocalDateTime> {
    let date = civil::Date::new(
        i16::try_from(year).ok()?,
        i8::try_from(month).ok()?,
        i8::try_from(day).ok()?,
    )
    .ok()?;
    let time = civil::Time::new(
        i8::try_from(hour).ok()?,
        i8::try_from(minute).ok()?,
        i8::try_from(second).ok()?,
        nanosecond,
    )
    .ok()?;
    Some(date.to_datetime(time))
}

/// Serde for an instant stored in a project or a result: written as RFC 3339 in UTC
/// with a `Z`, read back as RFC 3339 with any offset ([`parse_rfc3339`]).
pub mod serde_utc {
    use std::borrow::Cow;

    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    use super::{Offset, Timestamp};

    /// Write `instant` as RFC 3339 in UTC with a `Z`.
    #[allow(
        clippy::trivially_copy_pass_by_ref,
        reason = "serde's `with` passes a reference"
    )]
    pub fn serialize<S: Serializer>(instant: &Timestamp, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&super::write_rfc3339(*instant, Offset::UTC, true))
    }

    /// Read an RFC 3339 timestamp with any offset.
    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<Timestamp, D::Error> {
        parse(&Cow::<'de, str>::deserialize(deserializer)?)
    }

    fn parse<E: serde::de::Error>(text: &str) -> Result<Timestamp, E> {
        super::parse_rfc3339(text).ok_or_else(|| {
            E::custom(format!(
                "'{text}' is not an RFC 3339 timestamp with an offset, such as 2024-01-01T00:00:00Z"
            ))
        })
    }

    /// The same, for an optional instant.
    pub mod option {
        use super::{parse, Cow, Deserialize, Deserializer, Serialize, Serializer, Timestamp};

        struct Utc(Timestamp);

        impl Serialize for Utc {
            fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
                super::serialize(&self.0, serializer)
            }
        }

        /// Write a present instant as [`super::serialize`] does.
        #[allow(clippy::ref_option, reason = "serde's `with` passes a reference")]
        pub fn serialize<S: Serializer>(
            instant: &Option<Timestamp>,
            serializer: S,
        ) -> Result<S::Ok, S::Error> {
            match instant {
                Some(instant) => serializer.serialize_some(&Utc(*instant)),
                None => serializer.serialize_none(),
            }
        }

        /// Read a present instant as [`super::deserialize`] does.
        pub fn deserialize<'de, D: Deserializer<'de>>(
            deserializer: D,
        ) -> Result<Option<Timestamp>, D::Error> {
            Option::<Cow<'de, str>>::deserialize(deserializer)?
                .map(|text| parse(&text))
                .transpose()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn utc(text: &str) -> Timestamp {
        text.parse().unwrap()
    }

    #[test]
    fn zone_names_must_match_exactly() {
        assert_eq!(
            zone_name(&zone("America/New_York").unwrap()),
            "America/New_York"
        );
        assert_eq!(zone_name(&zone("UTC").unwrap()), "UTC");
        assert!(zone("america/new_york").is_none());
        assert!(zone("utc").is_none());
        assert!(zone("Etc/Unknown").is_none());
        assert!(zone("Factory").is_none());
        assert_eq!(zone_name(&zone("US/Eastern").unwrap()), "US/Eastern");
        assert!(zone("-05:00").is_none());
    }

    #[test]
    fn the_bundled_database_knows_cuba_kept_daylight_time_in_november_2026() {
        // IANA 2026f: Cuba did not fall back on 2026-11-01 and keeps -04:00 until
        // 2027-11-07. The database Tonans shipped before (2025b) said -05:00.
        let havana = zone("America/Havana").unwrap();
        assert_eq!(
            rfc3339_in(utc("2026-12-01T12:00:00Z"), &havana),
            "2026-12-01T08:00:00-04:00"
        );
    }

    #[test]
    fn instants_are_written_as_before() {
        assert_eq!(
            rfc3339(utc("2024-11-03T05:30:00Z")),
            "2024-11-03T05:30:00+00:00"
        );
        assert_eq!(
            rfc3339(utc("2024-11-03T05:30:00.5Z")),
            "2024-11-03T05:30:00.500+00:00"
        );
        assert_eq!(
            rfc3339(utc("2024-11-03T05:30:00.000012Z")),
            "2024-11-03T05:30:00.000012+00:00"
        );
        assert_eq!(
            rfc3339(utc("2024-11-03T05:30:00.000000012Z")),
            "2024-11-03T05:30:00.000000012+00:00"
        );
        let new_york = zone("America/New_York").unwrap();
        assert_eq!(
            rfc3339_in(utc("2024-11-03T05:30:00Z"), &new_york),
            "2024-11-03T01:30:00-04:00"
        );
        // Local mean time before 1883 rounds its seconds to the minute (-04:56:02).
        assert_eq!(
            rfc3339_in(utc("1850-01-01T12:00:00Z"), &new_york),
            "1850-01-01T07:03:58-04:56"
        );
        assert_eq!(
            local_text("2024-11-03T01:30".parse().unwrap()),
            "2024-11-03 01:30:00"
        );
    }

    #[test]
    fn stored_instants_use_z_and_read_back() {
        #[derive(serde::Serialize, serde::Deserialize, PartialEq, Debug)]
        struct Stored {
            #[serde(with = "serde_utc")]
            at: Timestamp,
            #[serde(
                with = "serde_utc::option",
                default,
                skip_serializing_if = "Option::is_none"
            )]
            maybe: Option<Timestamp>,
        }
        let stored = Stored {
            at: utc("2026-01-01T00:00:00.120Z"),
            maybe: Some(utc("2026-01-01T01:00:00Z")),
        };
        let json = serde_json::to_string(&stored).unwrap();
        assert_eq!(
            json,
            r#"{"at":"2026-01-01T00:00:00.120Z","maybe":"2026-01-01T01:00:00Z"}"#
        );
        assert_eq!(serde_json::from_str::<Stored>(&json).unwrap(), stored);
        let absent: Stored = serde_json::from_str(r#"{"at":"2025-12-31T19:00:00-05:00"}"#).unwrap();
        assert_eq!(
            absent,
            Stored {
                at: utc("2026-01-01T00:00:00Z"),
                maybe: None
            }
        );
        assert!(serde_json::from_str::<Stored>(r#"{"at":"2026-01-01"}"#).is_err());
    }

    #[test]
    fn rfc3339_accepts_what_it_always_has() {
        let midnight = utc("2024-01-01T05:00:00Z");
        for raw in [
            "2024-01-01T00:00:00-05:00",
            "2024-01-01t00:00:00-05:00",
            "2024-01-01 00:00:00-05:00",
            "2024-01-01T05:00:00Z",
            "2024-01-01T05:00:00z",
            "2024-01-01T00:00:00\u{2212}05:00",
            "2024-01-01T05:00:00.0000000009Z",
        ] {
            assert_eq!(parse_rfc3339(raw), Some(midnight), "{raw}");
        }
        assert_eq!(
            parse_rfc3339("2024-01-01T05:00:00.25Z"),
            Some(utc("2024-01-01T05:00:00.25Z"))
        );
        for raw in [
            "2024-01-01T00:00:00",
            "2024-01-01T00:00-05:00",
            "2024-01-01T00:00:00-0500",
            "2024-01-01T00:00:00-05",
            "2024-01-01T00:00:00+24:00",
            "2024-01-01T00:00:00+05:60",
            "2024-01-01T00:00:00.Z",
            "2024-01-01T00:00:00Z ",
            "2024-02-30T00:00:00Z",
            "2024-01-01T24:00:00Z",
            "2016-12-31T23:59:60Z",
            "2024-1-01T00:00:00Z",
            "2024-01-01T00:00:00Z[America/New_York]",
        ] {
            assert_eq!(parse_rfc3339(raw), None, "{raw}");
        }
    }

    #[test]
    fn local_readings_accept_what_they_always_have() {
        let reading: LocalDateTime = "2024-01-05T07:08:00".parse().unwrap();
        for (raw, pattern) in [
            ("2024-01-05T07:08:00", "%Y-%m-%dT%H:%M:%S"),
            ("2024-1-5T7:8:0", "%Y-%m-%dT%H:%M:%S"),
            (" 2024-01-05T 07:08:00", "%Y-%m-%dT%H:%M:%S"),
            ("2024-01-05 07:08:00", "%Y-%m-%d %H:%M:%S"),
            ("2024-01-0507:08:00", "%Y-%m-%d %H:%M:%S"),
            ("2024-01-05 \t 07:08:00", "%Y-%m-%d %H:%M:%S"),
            ("2024-01-05T07:08", "%Y-%m-%dT%H:%M"),
            ("+2024-01-05 07:08", "%Y-%m-%d %H:%M"),
        ] {
            assert_eq!(parse_local(raw, pattern), Some(reading), "{raw}");
        }
        for (raw, pattern) in [
            ("2024-01-05T07:08:00 ", "%Y-%m-%dT%H:%M:%S"),
            ("2024-01-05T07:08", "%Y-%m-%dT%H:%M:%S"),
            ("2024-01-05T07:08:00", "%Y-%m-%dT%H:%M"),
            ("2024-01-05t07:08:00", "%Y-%m-%dT%H:%M:%S"),
            ("2024-02-30T07:08:00", "%Y-%m-%dT%H:%M:%S"),
            ("2024-01-05T23:59:60", "%Y-%m-%dT%H:%M:%S"),
            ("20240-01-05T07:08:00", "%Y-%m-%dT%H:%M:%S"),
            ("2024-001-05T07:08:00", "%Y-%m-%dT%H:%M:%S"),
        ] {
            assert_eq!(parse_local(raw, pattern), None, "{raw}");
        }
    }

    #[test]
    fn local_readings_resolve_once_twice_or_never() {
        let new_york = zone("America/New_York").unwrap();
        let at = |text: &str| local_instant(&new_york, text.parse().unwrap());
        assert_eq!(
            at("2024-06-01T12:00"),
            LocalInstant::Single(utc("2024-06-01T16:00:00Z"))
        );
        assert_eq!(
            at("2024-11-03T01:30"),
            LocalInstant::Twice(utc("2024-11-03T05:30:00Z"), utc("2024-11-03T06:30:00Z"))
        );
        assert_eq!(at("2024-03-10T02:30"), LocalInstant::Never);
    }
}
