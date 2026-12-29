//! The limits while a person types them in a window. One line is half written most of the time, and the results of the other
//! lines stay on the page.
//!
//! What must not happen is a PASS that the wrong line could have changed. A line on the accuracy, the bandwidth, the rule, a
//! unit or a probe changes the results of the others. So a wrong line counts as one of those until it is clear that it is
//! only a limit: it names a channel of the captures, or begins to, and then a measurement. Until then no PASS is given, and
//! the settings are those of the last limits without such a line. The command line, MCP and the report refuse a wrong line.

use quarter_report::limits::fits;

use super::{known, limits, number, same_name, Answer, Ask, Bench};

/// What came of the limits as they are typed.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct SoFar {
    /// Each line that was not read, with its number and the reason.
    pub unread: Vec<(usize, String)>,
    /// The line of those that may change the results of the others. No PASS is given while there is one.
    pub doubtful: Option<usize>,
}

/// Words that only a line with a setting has, and how many letters of each may be wrong.
const SETTINGS: [(&str, usize); 5] = [("accuracy", 2), ("bandwidth", 2), ("rule", 1), ("unit", 1), ("probe", 1)];

/// Words that a line with a setting begins with.
const FIRST: [&str; 4] = ["accuracy", "bandwidth", "rule", "time"];

/// What can come after a channel beside a measurement: the lines on rails, clocks, resets, load steps and masks.
const ALSO: [&str; 9] = ["after", "before", "startup", "start-up", "amplitude", "release", "dip", "recover", "mask"];

/// Holds the captures against the limits as far as they can be read. `settled` is what was held last without a line in
/// doubt, and is kept up to date here. An error means that nothing is held: there is a line in doubt and no such limits yet.
pub fn hold(b: &mut Bench, text: &str, settled: &mut Option<Ask>) -> Result<SoFar, String> {
    let (mut good, mut bad) = (String::new(), vec![]);
    for (i, line) in text.trim_start_matches('\u{feff}').lines().enumerate() {
        let t = line.trim();
        let read = if t.is_empty() || t.starts_with('#') { Ok(()) } else { limits(t).map(drop) };
        match read {
            Ok(()) => good += line,
            Err(e) => bad.push((i + 1, t, e.split_once("\": ").map_or(e.clone(), |x| x.1.to_string()))),
        }
        good.push('\n');
    }
    let nothing = |b: &mut Bench, why: String| {
        b.unread.clear();
        b.hold(Ask::default());
        Err(why)
    };
    let mut ask = match limits(&good) {
        Ok(a) => a,
        Err(e) => return nothing(b, e),
    };
    let typing = settled.is_some();
    let open = bad.iter().find(|x| !only_a_limit(x.1, b, typing));
    // A setting that is gone from the text may be what the wrong line was.
    let doubtful = open.or_else(|| bad.first().filter(|_| settled.as_ref().is_some_and(|s| lost(s, &ask)))).map(|x| x.0);
    let so_far = SoFar { unread: bad.iter().map(|x| (x.0, x.2.clone())).collect(), doubtful };
    let Some(n) = doubtful else {
        b.unread = so_far.unread.iter().map(|u| u.0).collect();
        *settled = Some(ask.clone());
        b.hold(ask);
        return Ok(so_far);
    };
    let Some(last) = settled.as_ref() else { return nothing(b, limits(text).err().unwrap_or_default()) };
    (ask.accuracy, ask.offset, ask.rule, ask.bandwidth) = (last.accuracy, last.offset, last.rule, last.bandwidth);
    (ask.units, ask.probes) = (last.units.clone(), last.probes.clone());
    b.unread = so_far.unread.iter().map(|u| u.0).collect();
    b.hold(ask);
    let why = format!("Line {n} of the limits was not read and may change this result. Correct or delete line {n}.");
    for v in b.verdicts.iter_mut().filter(|v| v.answer == Answer::Held) {
        v.answer = Answer::NotChecked(why.clone());
    }
    Ok(so_far)
}

/// Whether a setting of the last limits is gone, or asks for less now.
fn lost(last: &Ask, now: &Ask) -> bool {
    now.accuracy < last.accuracy
        || last.offset.is_some_and(|l| now.offset.is_none_or(|n| n.1 != l.1 || n.0 < l.0))
        || now.rule != last.rule
        || last.bandwidth > 0. && now.bandwidth != last.bandwidth
        || last.units.iter().any(|l| !now.units.iter().any(|n| n.of == l.of && n.file == l.file))
        || last.probes.iter().any(|l| !now.probes.iter().any(|n| n.of == l.of && n.file == l.file))
}

/// Whether a line that cannot be read is a limit and nothing else, so that it changes no result of the others. `typing`:
/// also one that only begins as a limit does. Where this cannot be told, it is not.
fn only_a_limit(line: &str, b: &Bench, typing: bool) -> bool {
    let (file, rest) = line.split_once(':').map_or((None, line.trim()), |x| (Some(x.0.trim()), x.1.trim()));
    let small = rest.to_lowercase();
    // The words before a colon too: `accuracy: 3 %` is no file name. `CH4 prb <= 100 mV/A` is a probe too.
    if line.to_lowercase().split_whitespace().any(|w| w == "per" || w.ends_with("/a") || w.ends_with("a/v") || SETTINGS.iter().any(|s| apart(w, s.0) <= s.1)) {
        return false;
    }
    if small.starts_with("phase from ") {
        return true;
    }
    let signed = rest.contains(['<', '>', '≤', '≥']) || rest.contains("..");
    // `error: 1 V` and a probe written `CH1 10:1`: what stands before the colon is no file here, and nothing is compared.
    if !signed && file.is_some_and(|p| !p.contains('*') && !b.files.iter().any(|f| fits(p, &f.name))) {
        return false;
    }
    let names = names();
    let spaced = format!(" {small} ");
    // A measurement of a channel that is not in these captures. In percent it may be a word for the accuracy.
    if signed && !small.contains('%') && names.iter().any(|n| !small.starts_with(n.as_str()) && spaced.contains(&format!(" {n} "))) {
        return true;
    }
    let channels: Vec<&str> = b.rows.iter().map(|r| r.channel.as_str()).chain(b.files.iter().flat_map(|f| f.empty.iter().map(String::as_str))).collect();
    // A channel, and then a measurement.
    // `1 %` is not Keysight's channel `1`, and no other number with a sign of percent or of a limit is a channel.
    let is = |of: &str| !of.contains(['%', '<', '>', '≤', '≥', '±']) && channels.iter().any(|c| same_name(of, c) || number(of).is_some() && number(of) == number(c));
    // `CH1: max <= 3.6 V`: a colon behind a channel of these captures, and then a measurement with its limit.
    if signed && file.is_some_and(is) && names.iter().any(|n| begins_with(&small, n)) {
        return true;
    }
    let then = |tail: &str| match tail.trim().to_lowercase() {
        t if t.is_empty() => typing,
        t => signed || names.iter().any(|n| begins_with(&t, n) || typing && n.starts_with(t.as_str()) && !["unit", "probe"].iter().any(|s| s.starts_with(t.as_str()))),
    };
    if rest.match_indices(char::is_whitespace).map(|m| m.0).chain([rest.len()]).any(|i| is(&rest[..i]) && then(&rest[i..])) {
        return true;
    }
    if !typing || signed || small.contains('%') {
        return false;
    }
    // The beginning of a channel or of a file name.
    let Some(first) = small.split_whitespace().next() else { return file.is_some() };
    if FIRST.iter().any(|s| s.starts_with(first)) || !rest.contains(|c: char| c.is_alphanumeric() || c == '*') {
        return false;
    }
    let begun = format!("{rest}*");
    channels.iter().any(|c| same_name(&begun, c) || number(c).is_some_and(|n| ["ch", "channel"].iter().any(|p| same_name(&begun, &format!("{p}{n}")))))
        || file.is_none() && b.files.iter().any(|f| fits(&begun, &f.name))
        || "phase from ".starts_with(small.as_str())
}

/// Whether a text has this word, or these words, at its beginning.
fn begins_with(text: &str, words: &str) -> bool {
    text.strip_prefix(words).is_some_and(|rest| rest.is_empty() || rest.starts_with(char::is_whitespace))
}

/// All that can come after a channel, in small letters.
fn names() -> Vec<String> {
    known().iter().flat_map(|k| std::iter::once(k.name).chain(k.also.iter().copied())).chain(ALSO).map(str::to_lowercase).collect()
}

/// How many letters have to be changed, added, left out or swapped with the next to make one word of the other.
fn apart(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    if a.len().abs_diff(b.len()) > 2 {
        return a.len().abs_diff(b.len());
    }
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    d.iter_mut().enumerate().for_each(|(i, row)| row[0] = i);
    d[0].iter_mut().enumerate().for_each(|(j, x)| *x = j);
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let mut least = (d[i - 1][j] + 1).min(d[i][j - 1] + 1).min(d[i - 1][j - 1] + usize::from(a[i - 1] != b[j - 1]));
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                least = least.min(d[i - 2][j - 2] + 1);
            }
            d[i][j] = least;
        }
    }
    d[a.len()][b.len()]
}

#[cfg(test)]
mod tests {
    use super::apart;

    #[test]
    fn a_slip_of_a_letter_is_one_apart() {
        assert_eq!((apart("unit", "unit"), apart("uint", "unit"), apart("acuracy", "accuracy"), apart("prob", "probe"), apart("rise", "rule")), (0, 1, 1, 1, 2));
        assert!(apart("", "unit") == 4 && apart("frequency", "accuracy") > 2);
    }

    /// No measurement is so close to a setting that a limit is taken for one.
    #[test]
    fn no_measurement_reads_as_a_setting() {
        for n in super::names() {
            assert!(n.split_whitespace().all(|w| super::SETTINGS.iter().all(|s| apart(w, s.0) > s.1)), "{n}");
        }
    }
}
