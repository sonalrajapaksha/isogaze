use eframe::egui::Color32;
use isogaze_pipeline::{ResultCurrency, StageInspectionState};
use isogaze_verify::Verdict;
use serde_json::Value;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    Good,
    Caution,
    Bad,
    Info,
    Neutral,
}

impl Tone {
    pub fn color_for(self, ui: &eframe::egui::Ui) -> Color32 {
        let palette = crate::design::Palette::for_ui(ui);
        match self {
            Self::Good => palette.pass,
            Self::Caution => palette.caution,
            Self::Bad => palette.fault,
            Self::Info => palette.accent,
            Self::Neutral => palette.secondary,
        }
    }

    pub fn color(self) -> Color32 {
        let palette = crate::design::Theme::Dark.palette();
        match self {
            Self::Good => palette.pass,
            Self::Caution => palette.caution,
            Self::Bad => palette.fault,
            Self::Info => palette.accent,
            Self::Neutral => palette.secondary,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub text: String,
    pub tone: Tone,
}

impl Status {
    pub fn new(text: impl Into<String>, tone: Tone) -> Self {
        Self {
            text: text.into(),
            tone,
        }
    }
}

pub fn verdict_status(verdict: Verdict, currency: &ResultCurrency) -> Status {
    let (tag, name, tone) = match verdict {
        Verdict::Pass => ("PASS", "Pass", Tone::Good),
        Verdict::Warn => ("WARN", "Warning", Tone::Caution),
        Verdict::Fail => ("FAIL", "Fail", Tone::Bad),
        Verdict::NotApplicable => ("N/A", "Not Applicable", Tone::Neutral),
    };
    let qualifier = match currency {
        ResultCurrency::Current => return Status::new(format!("[{tag}] {name}"), tone),
        ResultCurrency::OutOfDate(_) => "[OUT OF DATE] earlier result was",
        ResultCurrency::Unknown(_) => "[NOT CONFIRMED] stored result was",
        ResultCurrency::NoPipeline => "[NOT CHECKED] saved report says",
    };
    let tone = match verdict {
        Verdict::Fail => Tone::Bad,
        _ => Tone::Caution,
    };
    Status::new(format!("{qualifier} {name}"), tone)
}

pub fn currency_notice(currency: &ResultCurrency) -> Option<Status> {
    let text = match currency {
        ResultCurrency::Current => return None,
        ResultCurrency::OutOfDate(reason) => format!(
            "[OUT OF DATE] {}. These results are from an earlier run.",
            capitalize_reason(reason)
        ),
        ResultCurrency::Unknown(reason) => format!(
            "[NOT CONFIRMED] {}. Isogaze cannot tell whether these results match the project.",
            clean(reason)
        ),
        ResultCurrency::NoPipeline => {
            "[NOT CHECKED] This project has no pipeline, so Isogaze cannot check its report against any inputs."
                .into()
        }
    };
    Some(Status::new(text, Tone::Caution))
}

pub(crate) fn capitalize_reason(reason: &str) -> String {
    let reason = clean(reason);
    let mut chars = reason.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

pub fn stage_status(state: &StageInspectionState, currency: &ResultCurrency) -> Status {
    match state {
        StageInspectionState::Completed if currency.is_current() => {
            Status::new("[OK] Completed", Tone::Good)
        }
        StageInspectionState::Completed => Status::new("[STORED] Completed", Tone::Neutral),
        StageInspectionState::NotRun => Status::new("[--] Not Run", Tone::Neutral),
        StageInspectionState::OutOfDate(_) => Status::new("[STALE] Out of Date", Tone::Caution),
        StageInspectionState::CurrencyUnknown(_) => {
            Status::new("[UNKNOWN] Not Confirmed", Tone::Caution)
        }
        StageInspectionState::Damaged(_) => Status::new("[ERR] Damaged", Tone::Bad),
        StageInspectionState::MissingArtifact => Status::new("[MISS] Missing", Tone::Bad),
    }
}

pub fn clean(text: &str) -> String {
    let mut shown = String::with_capacity(text.len());
    for character in text.chars() {
        match character {
            '\u{061C}'
            | '\u{200E}'
            | '\u{200F}'
            | '\u{202A}'..='\u{202E}'
            | '\u{2066}'..='\u{2069}' => {
                shown.push_str(&format!("\\u{{{:04X}}}", character as u32));
            }
            character if character.is_control() => shown.push(' '),
            character => shown.push(character),
        }
    }
    shown
}

pub fn number(value: f64) -> String {
    if value != 0.0 && !(1e-3..1e4).contains(&value.abs()) {
        format!("{value:e}")
    } else {
        value.to_string()
    }
}

pub fn readable_name(key: &str) -> String {
    let key = key.rsplit('.').next().unwrap_or(key);
    let spaced = key.replace(['_', '-'], " ");
    let mut chars = spaced.chars();
    chars.next().map_or_else(String::new, |first| {
        first.to_uppercase().chain(chars).collect()
    })
}

pub fn readable_parameter(key: &str, unit: Option<&str>) -> String {
    let clean_key = clean(key);
    let suffix = unit.filter(|unit| !unit.is_empty()).map(|unit| {
        unit.to_ascii_lowercase()
            .replace('/', "_")
            .replace('²', "2")
            .replace('³', "3")
    });
    let key = suffix
        .as_deref()
        .and_then(|unit| clean_key.strip_suffix(&format!("_{unit}")))
        .unwrap_or(&clean_key);
    readable_name(key)
}

pub fn parameter_identity(document: &str, key: &str, unit: Option<&str>) -> String {
    format!(
        "{}\n{} · {}",
        readable_parameter(key, unit),
        clean(document),
        clean(key)
    )
}

pub fn evidence_identity(key: &str) -> String {
    if key.contains('.') {
        format!("{} · {}", readable_name(key), clean(key))
    } else {
        readable_name(key)
    }
}

pub fn compact_number(value: f64, limits: &[f64]) -> String {
    if !value.is_finite() {
        return number(value);
    }
    for precision in 5..=16 {
        let rounded = format!("{value:.precision$e}")
            .parse::<f64>()
            .unwrap_or(value);
        if limits
            .iter()
            .all(|limit| value.partial_cmp(limit) == rounded.partial_cmp(limit))
        {
            return number(rounded);
        }
    }
    number(value)
}

pub fn range_labels(min: f64, max: f64) -> [String; 2] {
    if !min.is_finite() || !max.is_finite() {
        return [number(min), number(max)];
    }
    let scale = min.abs().max(max.abs());
    let scientific = scale != 0.0 && !(1e-3..1e5).contains(&scale);
    let round = |value: f64, precision: usize| {
        format!("{value:.precision$e}")
            .parse::<f64>()
            .unwrap_or(value)
    };
    let precision = (3..6)
        .find(|precision| min == max || round(min, *precision) < round(max, *precision))
        .unwrap_or(6);
    [min, max].map(|value| {
        if value == 0.0 {
            return "0".to_owned();
        }
        let rounded = round(value, precision);
        let non_zero = if rounded == 0.0 { value } else { rounded };
        if scientific || non_zero.abs() < 1e-6 {
            format!("{non_zero:e}")
        } else {
            non_zero.to_string()
        }
    })
}

pub fn short_verdict(verdict: Verdict, currency: &ResultCurrency) -> String {
    let word = match verdict {
        Verdict::Pass => "pass",
        Verdict::Warn => "warning",
        Verdict::Fail => "fail",
        Verdict::NotApplicable => "not applicable",
    };
    match currency {
        ResultCurrency::Current => word.to_uppercase(),
        ResultCurrency::OutOfDate(_) => format!("Earlier: {word}"),
        ResultCurrency::Unknown(_) => format!("Unconfirmed: {word}"),
        ResultCurrency::NoPipeline => format!("Stored: {word}"),
    }
}

pub fn difference(value: f64) -> String {
    let rounded = format!("{value:.5e}").parse().unwrap_or(value);
    let sign = if value > 0.0 { "+" } else { "" };
    format!("{sign}{}", number(rounded))
}

pub fn with_unit(value: &str, unit: &str) -> String {
    if unit.is_empty() {
        value.into()
    } else {
        format!("{value} {}", clean(unit))
    }
}

pub fn json_text(value: &Value) -> String {
    match value {
        Value::Null => "none".into(),
        Value::Number(found) => found.as_f64().map_or_else(|| found.to_string(), number),
        Value::String(text) => clean(text),
        Value::Array(items) => {
            let items: Vec<_> = items.iter().map(json_text).collect();
            format!("[{}]", items.join(", "))
        }
        Value::Object(fields) => {
            let fields: Vec<_> = fields
                .iter()
                .map(|(name, value)| format!("{}: {}", clean(name), json_text(value)))
                .collect();
            format!("{{{}}}", fields.join(", "))
        }
        Value::Bool(value) => value.to_string(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn rounding_preserves_which_side_of_each_limit_a_measurement_is_on() {
        for (value, limits) in [
            (0.0009999999999999992, vec![0.001]),
            (1.000000000001, vec![1.0, 2.0]),
            (-0.9999999999, vec![-1.0]),
            (0.001, vec![0.001]),
        ] {
            let displayed = compact_number(value, &limits).parse::<f64>().unwrap();
            for limit in limits {
                assert_eq!(value.partial_cmp(&limit), displayed.partial_cmp(&limit));
            }
        }
        assert_eq!(compact_number(9.999999999999992e-4, &[2.0]), "0.001");
    }

    #[test]
    fn only_a_current_result_shows_a_plain_verdict() {
        let doubts = [
            ResultCurrency::OutOfDate("the case changed".into()),
            ResultCurrency::Unknown("the case is unreadable".into()),
            ResultCurrency::NoPipeline,
        ];
        for verdict in [
            Verdict::Pass,
            Verdict::Warn,
            Verdict::Fail,
            Verdict::NotApplicable,
        ] {
            let current = verdict_status(verdict, &ResultCurrency::Current);
            for doubt in &doubts {
                let shown = verdict_status(verdict, doubt);
                assert_ne!(shown.text, current.text);
                assert_ne!(shown.tone, Tone::Good);
                assert!(!shown.text.contains("PASS"), "{}", shown.text);
                assert!(currency_notice(doubt).is_some());
            }
        }
        assert_eq!(
            verdict_status(Verdict::Pass, &ResultCurrency::Current),
            Status::new("[PASS] Pass", Tone::Good)
        );
        assert_eq!(currency_notice(&ResultCurrency::Current), None);
    }

    #[test]
    fn verdicts_differ_without_their_color() {
        let shown: std::collections::BTreeSet<_> = [
            Verdict::Pass,
            Verdict::Warn,
            Verdict::Fail,
            Verdict::NotApplicable,
        ]
        .map(|verdict| verdict_status(verdict, &ResultCurrency::Current).text)
        .into();
        assert_eq!(shown.len(), 4);
    }

    #[test]
    fn untrusted_text_is_shown_whole_with_its_control_characters_visible() {
        let long = format!("ok\n\x1b[31m\u{202E}{}end", "x".repeat(5000));
        let shown = clean(&long);
        assert!(shown.starts_with("ok  [31m\\u{202E}xxx") && shown.ends_with("xend"));
        assert_eq!(shown.matches('x').count(), 5000);
    }

    #[test]
    fn numbers_that_differ_never_look_the_same() {
        for (a, b) in [
            (0.0200000001, 0.02),
            (210_000_000_001.0, 210e9),
            (1.0000001e-6, 1e-6),
        ] {
            assert_ne!(number(a), number(b));
            assert_eq!(number(a).parse::<f64>().unwrap(), a);
        }
        assert_eq!(difference(0.015 - 0.02), "-0.005");
        assert_eq!(difference(3e10), "+3e10");
    }

    #[test]
    fn range_labels_are_short_and_share_one_notation() {
        assert_eq!(
            range_labels(2.4768533591139e-4, 0.003969619982227531),
            ["0.0002477", "0.00397"]
        );
        assert_eq!(
            range_labels(6.6803221e-5, 0.016822906),
            ["0.0000668", "0.01682"]
        );
        assert_eq!(
            range_labels(1.05064e-5, 0.017495568),
            ["0.00001051", "0.0175"]
        );
        assert_eq!(range_labels(1e-6, 5e-4), ["1e-6", "5e-4"]);
        assert_eq!(range_labels(0.0, 0.0626), ["0", "0.0626"]);
        assert_eq!(range_labels(1e-4, 13.5), ["0.0001", "13.5"]);
        assert_eq!(range_labels(0.0, 50000.0), ["0", "50000"]);
        assert_eq!(range_labels(0.0, 125000.0), ["0", "1.25e5"]);
        assert_eq!(range_labels(100.0, 170.26), ["100", "170.3"]);
        assert_eq!(range_labels(100.001, 100.002), ["100.001", "100.002"]);
        let tiny = range_labels(1e-9, 0.05);
        assert_ne!(tiny[0], "0");
        for [min, max] in [
            [-1.234567891e-300, 9.87654321e-300],
            [-123456.789012, 987654.321098],
            [1.00000001, 1.00000002],
        ] {
            let labels = range_labels(min, max);
            assert!(
                labels.iter().map(String::len).sum::<usize>() <= 26,
                "{labels:?}"
            );
        }
    }
}
