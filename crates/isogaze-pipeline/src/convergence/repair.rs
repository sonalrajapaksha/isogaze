use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use std::fmt::Write;

const FIRST_STEP_DIVISOR: f64 = 10.;
const SMALLEST_FIRST_STEP: f64 = 1e-3;
const SMALLEST_INCREMENT: f64 = 1e-8;
const LEAST_INCREMENTS: u32 = 1000;
const SETTLING: &str = "_SETTLING";
const SETTLING_CURVE: &str = "0.,0.,0.2,0.01,1.,1.\n";

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, JsonSchema,
)]
#[serde(rename_all = "snake_case")]
pub enum Repair {
    SmallerFirstStep,
    SettledContact,
    BetterMesh,
}

impl Repair {
    pub(crate) const AUTOMATIC: [Self; 2] = [Self::SmallerFirstStep, Self::SettledContact];

    pub const fn name(self) -> &'static str {
        match self {
            Self::SmallerFirstStep => "a smaller first step",
            Self::SettledContact => "contact settled before the load",
            Self::BetterMesh => "a better mesh at that place",
        }
    }

    pub(crate) const fn reason(self) -> &'static str {
        match self {
            Self::SmallerFirstStep => {
                "The solver found no equilibrium for the size of its load steps. A smaller first step starts closer to a known state. The loads and the model stay the same."
            }
            Self::SettledContact => {
                "The parts touched and were loaded at the same time. Now 1% of the load closes the contacts first, and the rest follows. The full load at the end stays the same."
            }
            Self::BetterMesh => {
                "The solver stopped at one place, and other load steps did not help. The mesh got elements of half the size there. The shape, the loads and the materials stay the same."
            }
        }
    }

    pub(crate) fn apply(self, deck: &str) -> Option<String> {
        match self {
            Self::SmallerFirstStep => smaller_first_step(deck),
            Self::SettledContact => settled_contact(deck),
            Self::BetterMesh => None,
        }
    }
}

fn keyword(line: &str) -> Option<String> {
    (line.starts_with('*') && !line.starts_with("**")).then(|| {
        line.split(',')
            .next()
            .unwrap_or_default()
            .trim()
            .to_ascii_uppercase()
    })
}

fn with_more_increments(line: &str) -> String {
    line.split(',')
        .map(|word| {
            let mut sides = word.split('=');
            match (sides.next(), sides.next().map(str::parse::<u32>)) {
                (Some(name), Some(Ok(count))) if name.trim().eq_ignore_ascii_case("INC") => {
                    format!("INC={}", count.max(LEAST_INCREMENTS))
                }
                _ => word.to_owned(),
            }
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn smaller_first_step(deck: &str) -> Option<String> {
    let mut repaired = String::with_capacity(deck.len());
    let mut is_changed = false;
    let mut after_static = false;
    for line in deck.lines() {
        let card = keyword(line);
        if card.as_deref() == Some("*STEP") {
            let _ = writeln!(repaired, "{}", with_more_increments(line));
            continue;
        }
        if after_static && card.is_none() {
            let numbers: Vec<f64> = line
                .split(',')
                .map_while(|word| word.trim().parse().ok())
                .collect();
            if let [first, total, ..] = numbers[..] {
                let next = (first / FIRST_STEP_DIVISOR).max(SMALLEST_FIRST_STEP * total);
                if next < first {
                    let smallest = numbers.get(2).map_or(SMALLEST_INCREMENT * total, |given| {
                        given.min(SMALLEST_INCREMENT * total)
                    });
                    let largest = numbers.get(3).map_or(total, |given| given.min(total));
                    let _ = writeln!(repaired, "{next:e},{total:e},{smallest:e},{largest:e}");
                    is_changed = true;
                    after_static = false;
                    continue;
                }
            }
        }
        after_static = card.as_deref() == Some("*STATIC");
        repaired.push_str(line);
        repaired.push('\n');
    }
    is_changed.then_some(repaired)
}

fn settled_contact(deck: &str) -> Option<String> {
    let has = |name: &str| {
        deck.lines()
            .any(|line| keyword(line).as_deref() == Some(name))
    };
    if !has("*CONTACT PAIR") || has("*AMPLITUDE") {
        return None;
    }
    let mut repaired = String::with_capacity(deck.len() + 200);
    let mut steps = 0;
    let mut is_static = false;
    let mut is_changed = false;
    for line in deck.lines() {
        let card = keyword(line);
        match card.as_deref() {
            Some("*STEP") => {
                steps += 1;
                if steps == 1 {
                    let _ = write!(repaired, "*AMPLITUDE,NAME={SETTLING}\n{SETTLING_CURVE}");
                }
            }
            Some("*STATIC") => is_static = true,
            Some("*END STEP") => is_static = false,
            _ => {}
        }
        repaired.push_str(line);
        if steps == 1
            && is_static
            && matches!(card.as_deref(), Some("*CLOAD" | "*DLOAD" | "*BOUNDARY"))
            && !line.to_ascii_uppercase().contains("FIXED")
        {
            let _ = write!(repaired, ",AMPLITUDE={SETTLING}");
            is_changed = true;
        }
        repaired.push('\n');
    }
    is_changed.then_some(repaired)
}

#[cfg(test)]
mod tests {
    use super::*;

    const DECK: &str = "*NODE\n1,0,0,0\n*BOUNDARY\nfoot,1,3\n*CONTACT PAIR,INTERACTION=I\nS,M\n*STEP,NLGEOM,INC=200\n*STATIC\n1e-1,1.,1e-5,2.5e-1\n*BOUNDARY\ntop,3,3,-1.\n*CLOAD\n1,1,5.\n*END STEP\n*STEP,NLGEOM,INC=2000\n*STATIC\n1e-3,1.\n*CLOAD\n1,1,9.\n*END STEP\n";

    #[test]
    fn a_smaller_first_step_keeps_the_loads() {
        let repaired = Repair::SmallerFirstStep.apply(DECK).unwrap();
        assert!(repaired.contains("*STEP,NLGEOM,INC=1000\n*STATIC\n1e-2,1e0,1e-8,2.5e-1\n"));
        assert!(repaired.contains("*STEP,NLGEOM,INC=2000\n*STATIC\n1e-3,1.\n"));
        assert!(repaired.contains("1,1,5.") && repaired.contains("top,3,3,-1."));
        assert_eq!(
            Repair::SmallerFirstStep.apply("*STEP\n*FREQUENCY\n3\n"),
            None
        );
    }

    #[test]
    fn contact_settles_in_the_first_step_only() {
        let repaired = Repair::SettledContact.apply(DECK).unwrap();
        assert_eq!(repaired.matches("AMPLITUDE=_SETTLING").count(), 2);
        assert!(repaired.contains("*BOUNDARY\nfoot,1,3\n"));
        assert!(repaired.contains("*CLOAD\n1,1,9.\n"));
        let without = DECK.replace("*CONTACT PAIR,INTERACTION=I\nS,M\n", "");
        assert_eq!(Repair::SettledContact.apply(&without), None);
    }
}
