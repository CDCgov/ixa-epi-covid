use std::path::PathBuf;

use ixa::{ExecutionPhase, prelude::*};

use crate::{
    abort_run, disease, error::ModelError, importation, interventions, isolation, parameters,
    population, reports, symptoms,
};

pub fn initialize_model(
    context: &mut Context,
    seed: u64,
    max_time: f64,
    synth_population_override: Option<PathBuf>,
) -> Result<(), ModelError> {
    context.init_random(seed);
    parameters::init(context)?;

    context.add_plan_with_phase(
        max_time,
        move |context| {
            context.shutdown();
        },
        ExecutionPhase::Last,
    );
    context.set_start_time(-1000.0);

    disease::init_settings_and_rates(context)?;
    info!("Settings and rate library initialized");

    population::init(context, synth_population_override)?;
    info!("Population loaded");

    symptoms::init(context)?;
    info!("Symptom progression initialized");

    isolation::init(context)?;
    info!("Isolation guidance initialized");

    disease::init_transmission_loop(context);
    info!("Transmission loop scheduled");

    importation::init(context)?;
    info!("Infection importation initialized");

    interventions::init(context)?;
    info!("Interventions initialized");

    reports::init(context)?;
    info!("Reports initialized");

    abort_run::init(context);
    info!("Setup complete");

    Ok(())
}
