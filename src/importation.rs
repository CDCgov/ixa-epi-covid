use std::path::PathBuf;

use ixa::core_epi::prelude::*;
use ixa::prelude::*;
use ixa::{csv, define_rng, trace};
use rand_distr::{Binomial, Uniform};
use serde::{Deserialize, Serialize};

use crate::disease::{Alive, InfectionStatus, Person, PersonId};
use crate::error::ModelError;
use crate::parameters::{ContextParametersExt, Params, RateFnType};

define_rng!(ImportationRng);

#[derive(Clone, Serialize, Deserialize, Debug)]
pub struct ImportCasesFromFile {
    pub include: bool,
    pub filename: Option<PathBuf>,
}

#[derive(Deserialize, Debug)]
struct ImportationRecord {
    time: f64,
    imported_infections: usize,
}

fn seed_initial_infection(context: &mut Context, person: PersonId, duration: f64) {
    let infection_time = if duration > 0.0 {
        let uniform = Uniform::new(-duration, 0.0).unwrap();
        context.sample_distr(ImportationRng, uniform)
    } else {
        0.0
    };
    context.add_plan(infection_time, move |ctx| {
        ctx.transmit(None, person, None);
    });
}

fn load_initial_prevalence(context: &mut Context) {
    let &Params {
        initial_prevalence,
        ref infectiousness_rate_fn,
        ..
    } = context.get_params();

    if initial_prevalence <= 0.0 {
        return;
    }

    let duration = match *infectiousness_rate_fn {
        RateFnType::Constant { duration, .. } => duration,
    };

    let pop_size = context.get_entity_count::<Person>() as u64;
    if pop_size == 0 {
        return;
    }

    let binom = Binomial::new(pop_size, initial_prevalence).unwrap();
    let count = context.sample_distr(ImportationRng, binom) as usize;
    trace!("Seeding {count} susceptibles with initial prevalence {initial_prevalence}.");

    let susceptibles = context.sample_entities(
        ImportationRng,
        with!(Person, InfectionStatus::Susceptible),
        count,
    );
    for person in susceptibles {
        seed_initial_infection(context, person, duration);
    }
}

fn plan_importations(context: &mut Context, imported_infections: usize, time: f64) {
    context.add_plan(time, move |ctx| {
        let targets = ctx.sample_entities(ImportationRng, Person, imported_infections);
        for target in targets {
            if ctx.infection_time(target).is_none() && ctx.get_property::<Person, Alive>(target).0 {
                trace!("Importing infection for {target} at time {time}.");
                ctx.transmit(None, target, None);
            }
        }
    });
}

fn load_importation_timeseries(context: &mut Context) -> Result<(), ModelError> {
    let imported = context.get_params().imported_cases_timeseries.clone();
    if !imported.include {
        return Ok(());
    }
    let Some(filename) = imported.filename else {
        return Err(ModelError::ModelError(
            "Importation from file is turned on but no filename was provided.".to_string(),
        ));
    };

    let mut reader = csv::Reader::from_path(filename)?;
    let mut raw_record = csv::ByteRecord::new();
    let headers = reader.byte_headers()?.clone();

    while reader.read_byte_record(&mut raw_record)? {
        let record: ImportationRecord = raw_record.deserialize(Some(&headers))?;
        plan_importations(context, record.imported_infections, record.time);
    }
    Ok(())
}

pub fn init(context: &mut Context) -> Result<(), ModelError> {
    load_initial_prevalence(context);
    load_importation_timeseries(context)?;
    Ok(())
}
