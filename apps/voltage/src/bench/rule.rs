//! The decision rule: what is said of a value that is closer to its limit than it can be told.
//!
//! Strict, the default: such a value is Not checked. `rule simple` is typed in the limits, and then the value alone decides,
//! but only where the doubt is small beside the limits. The cap is that of UKAS LAB 48 (edition 5), example 13, second rule:
//! the width of the limits over twice the expanded uncertainty is at least 2. The doubt stands for that uncertainty, so a
//! value in volts or amperes needs the line of the accuracy: without it the doubt has only the steps of the converter in it.
//! A limit with one end has no width, so the simple rule does not reach it.

use quarter_report::limits::hold;

use super::{Answer, Row, What};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Rule {
    #[default]
    Strict,
    Simple,
}

/// The least that the width of the limits over twice the doubt may be.
pub const CAP: f64 = 2.;

/// The dust of a sum, as `quarter_report::limits` takes it: 1.9 - 1.8 is a hair under 0.1 in a computer.
const DUST: f64 = 1e-12;

/// What stands behind a value that the simple rule decided inside its doubt.
pub const NOTE: &str = "closer to its limit than the doubt, up to 50 % risk of a wrong verdict";

/// Holds a value so that one which lies exactly its doubt from the limit is told, also after the rounding of a sum.
fn strict(value: f64, doubt: f64, least: Option<f64>, most: Option<f64>, why: &str) -> Answer {
    let close = |l: f64| doubt - (value - l).abs() > DUST * value.abs().max(l.abs());
    let doubt = if least.into_iter().chain(most).any(close) { doubt } else { 0. };
    hold(value, doubt, least, most, why)
}

impl Rule {
    pub fn word(self) -> &'static str {
        match self { Rule::Strict => "strict", Rule::Simple => "simple" }
    }

    /// The rule in words, for the page.
    pub fn says(self) -> &'static str {
        match self {
            Rule::Strict => "Decision rule: strict. A value that is closer to its limit than the uncertainty is not checked, and never passed.",
            Rule::Simple => "Decision rule: simple, as typed in the limits. A value inside the limits passes and one outside fails, also closer to a limit than the uncertainty. Then the risk of a wrong verdict is up to 50 %, and the row says so. This is done only where the limits have two ends that lie at least 4 times the uncertainty apart, the cap of UKAS LAB 48, example 13, and for a voltage or a current only when the accuracy was given. Everywhere else, and in the power budget, the strict rule holds.",
        }
    }

    pub(super) fn hold(self, value: f64, doubt: f64, least: Option<f64>, most: Option<f64>, why: &str) -> Answer {
        let said = match strict(value, doubt, least, most, why) {
            Answer::NotChecked(said) if self == Rule::Simple && value.is_finite() => said,
            answer => return answer,
        };
        let (Some(low), Some(high)) = (least, most) else {
            return Answer::NotChecked(format!("{said} The simple rule needs a range: a limit with one end has no width to hold the doubt against."));
        };
        if high - low < 2. * CAP * doubt * (1. - 1e-9) {
            return Answer::NotChecked(format!("{said} The simple rule is not allowed here: the limits have to lie at least 4 times the doubt apart, and they lie {:.1} times.", ((high - low) / doubt * 10.).floor() / 10.));
        }
        hold(value, 0., least, most, why)
    }

    /// Whether the simple rule gave an answer that the strict one does not give.
    pub(super) fn risky(self, value: Option<f64>, doubt: Option<f64>, least: Option<f64>, most: Option<f64>, answer: &Answer) -> bool {
        let (Some(value), Some(doubt)) = (value, doubt) else { return false };
        self == Rule::Simple && !matches!(answer, Answer::NotChecked(_)) && matches!(strict(value, doubt, least, most, ""), Answer::NotChecked(_))
    }
}

/// Samples from which a mean is one of many, and the different codes of the converter that they have to have.
const MANY: usize = 1000;
const CODES: usize = 8;

/// What the limits say of the doubt of a value and of the rule.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub(crate) struct By {
    /// As a part of the largest value of a channel.
    pub accuracy: f64,
    /// The second part of the accuracy, a plain amount in volts or amperes.
    pub offset: Option<(f64, &'static str)>,
    pub rule: Rule,
}

impl By {
    /// The second part of the accuracy for a channel of this unit, 0 when it is of another one.
    pub fn amount(&self, r: &Row) -> f64 {
        match (self.offset, &r.probe) {
            // The offset of the input, as amperes through the probe.
            (Some((v, "V")), Some(Ok(p))) => v / p.volts,
            (Some((v, unit)), _) if unit == r.unit => v,
            _ => 0.,
        }
    }

    /// How many steps of the converter are taken as doubt. Two, since a scope's own readout can be two steps from its file:
    /// that is its offset. Of a mean or an RMS whose offset was given in volts only the rounding is left. Each sample is
    /// rounded by half a step at most, so their mean is no further off than that, and neither is their RMS.
    pub fn steps(&self, w: What, r: &Row) -> f64 {
        let averaged = w == What::Mean || w == What::Rms && r.band.is_none();
        if averaged && self.amount(r) > 0. && r.unsure.is_empty() && r.step > 0. && r.samples.len() >= MANY && many_codes(&r.samples, r.step) { 0.5 } else { 2. }
    }

    /// Holds a value in volts or amperes.
    pub fn hold(&self, value: f64, doubt: f64, least: Option<f64>, most: Option<f64>, why: &str) -> Answer {
        if self.rule == Rule::Strict || self.accuracy > 0. {
            return self.rule.hold(value, doubt, least, most, why);
        }
        match strict(value, doubt, least, most, why) {
            Answer::NotChecked(said) => Answer::NotChecked(format!("{said} The simple rule needs the accuracy of the scope and its probe: add a line such as accuracy 1.5 % + 10 mV")),
            answer => answer,
        }
    }
}

/// Whether the samples lie on many different steps of the converter.
fn many_codes(y: &[f64], step: f64) -> bool {
    let mut seen: Vec<i64> = vec![];
    for v in y {
        let code = (v / step).round() as i64;
        if !seen.contains(&code) {
            seen.push(code);
            if seen.len() >= CODES {
                return true;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    /// UKAS LAB 48, edition 5, example 13: https://ukas.com/wp-content/uploads/2023/05/LAB-48-Decision-rules-and-statements-of-conformity.pdf
    /// Limits 1.5 to 1.9 and a standard uncertainty of 0.05, so 0.1 expanded. With a guard band of 0.1 it passes 1.7, 1.75 and
    /// 1.8, and not 1.85 and 1.9. With simple acceptance under the cap it passes all five and fails what is above 1.9. Where the
    /// paper writes FAIL inside the guard band, for it has two answers only, the strict rule here says Not checked.
    #[test]
    fn the_table_of_lab_48_comes_out() {
        let (low, high, u) = (Some(1.5), Some(1.9), 0.1);
        for (value, strict, simple) in [(1.7, true, true), (1.75, true, true), (1.8, true, true), (1.6, true, true), (1.85, false, true), (1.9, false, true)] {
            let answer = Rule::Strict.hold(value, u, low, high, "");
            assert_eq!(answer == Answer::Held, strict, "strict {value}: {answer:?}");
            assert!(strict || matches!(answer, Answer::NotChecked(_)), "strict {value}: {answer:?}");
            let answer = Rule::Simple.hold(value, u, low, high, "");
            assert_eq!(answer == Answer::Held, simple, "simple {value}: {answer:?}");
            assert_eq!(Rule::Simple.risky(Some(value), Some(u), low, high, &answer), !strict, "{value}");
        }
        assert!(matches!(Rule::Strict.hold(1.95, u, low, high, ""), Answer::NotChecked(_)));
        assert_eq!(Rule::Simple.hold(1.95, u, low, high, ""), Answer::Crossed);
        assert_eq!((Rule::Strict.hold(2.1, u, low, high, ""), Rule::Simple.hold(2.1, u, low, high, "")), (Answer::Crossed, Answer::Crossed));
    }

    /// The cap: the width over twice the doubt is 2 for a doubt of 0.1 and less for any more. A limit with one end has no width.
    #[test]
    fn the_simple_rule_stops_at_the_cap_and_at_a_limit_with_one_end() {
        let why = |a: Answer| match a { Answer::NotChecked(w) => w, a => panic!("{a:?}") };
        // 3.96 times: never told as the 4.0 that it needs.
        let said = why(Rule::Simple.hold(1.85, 0.101, Some(1.5), Some(1.9), ""));
        assert!(said.contains("not allowed here") && said.contains("lie 3.9 times"), "{said}");
        // 3.2 to 3.4 V with 3 % of 3.4 V: the example that stood in the guide. Its index is about 1.
        assert!(why(Rule::Simple.hold(3.35, 0.102, Some(3.2), Some(3.4), "")).contains("lie 1.9 times"));
        assert!(why(Rule::Simple.hold(1.85, 0.1, None, Some(1.9), "")).contains("needs a range"));
        // Far enough from its limit it passes under both rules, with one end too.
        assert_eq!(Rule::Simple.hold(1.7, 0.1, None, Some(1.9), ""), Answer::Held);
        assert!(matches!(Rule::Simple.hold(f64::NAN, 0.1, Some(1.5), Some(1.9), ""), Answer::NotChecked(_)));
    }

    /// 1.9 - 1.8 is 0.09999999999999987 in a computer. A real step nearer to the limit is still too close.
    #[test]
    fn a_value_exactly_its_doubt_from_the_limit_is_told() {
        assert!(1.9f64 - 1.8 < 0.1);
        assert_eq!(Rule::Strict.hold(1.8, 0.1, None, Some(1.9), ""), Answer::Held);
        assert_eq!(Rule::Strict.hold(1.8, 0.1, Some(1.9), None, ""), Answer::Crossed);
        assert!(matches!(Rule::Strict.hold(1.8 + 1e-9, 0.1, None, Some(1.9), ""), Answer::NotChecked(_)));
    }
}
