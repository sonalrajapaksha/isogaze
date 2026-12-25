use crate::CliError;
use isogaze_verify::hand_calc::{HandCalcRequest, evaluate};
use std::fs;

pub(crate) fn run(args: &[String]) -> Result<(), CliError> {
    if args.len() == 1 && (args[0] == "--help" || args[0] == "-h" || args[0] == "domains") {
        println!(
            "domains: beam, plate, bolt, weld, shaft, bearing, spring, pressure_vessel, column, contact_stress"
        );
        return Ok(());
    }
    if args.len() != 1 {
        return Err(CliError::invalid(
            "usage: isogaze hand-calc <request.json|domains>",
        ));
    }
    let bytes = fs::read(&args[0])
        .map_err(|error| CliError::invalid(format!("cannot read {}: {error}", args[0])))?;
    let request: HandCalcRequest = serde_json::from_slice(&bytes)
        .map_err(|error| CliError::invalid(format!("invalid hand-calc request: {error}")))?;
    let result = evaluate(&request).map_err(|error| CliError::invalid(error.to_string()))?;
    let json = serde_json::to_string_pretty(&result)
        .map_err(|error| CliError::invalid(error.to_string()))?;
    println!("{json}");
    Ok(())
}
