use std::{ffi::OsStr, fmt::Display};

pub const REQUIRE_TOOLS: &str = "ISOGAZE_REQUIRE_TEST_TOOLS";

#[track_caller]
pub fn skip(reason: impl Display) {
    if requires_tools(std::env::var_os(REQUIRE_TOOLS).as_deref()) {
        panic!("{REQUIRE_TOOLS} is set, so this test cannot skip {reason}");
    }
    eprintln!("skipping {reason}");
}

fn requires_tools(value: Option<&OsStr>) -> bool {
    value.is_some_and(|value| !value.is_empty() && value != "0")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_set_variable_turns_skips_into_failures() {
        for (value, required) in [
            (None, false),
            (Some(""), false),
            (Some("0"), false),
            (Some("1"), true),
            (Some("true"), true),
        ] {
            assert_eq!(requires_tools(value.map(OsStr::new)), required, "{value:?}");
        }
    }
}
