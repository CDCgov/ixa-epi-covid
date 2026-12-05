use ixa::prelude::*;
use serde::{Deserialize, Serialize};

use crate::disease::{Age, InfectionStatus, Person};
use crate::error::ModelError;
use crate::symptoms::SymptomStatus;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct PersonPropertyIncidenceReport {
    t_upper: f64,
    age: u8,
    event: String,
    count: u32,
}

define_report!(PersonPropertyIncidenceReport);

pub fn init(context: &mut Context, file_name: &str, period: f64) -> Result<(), ModelError> {
    context.add_report::<PersonPropertyIncidenceReport>(file_name)?;

    context.track_periodic_value_change_counts::<Person, (Age,), InfectionStatus, _>(
        period,
        move |context, counter| {
            let t_upper = context.get_current_time();
            if t_upper >= 0.0 {
                for (stratum, count) in counter.iter() {
                    let (age, infection_status) = stratum;
                    context.send_report(PersonPropertyIncidenceReport {
                        t_upper,
                        age: age.0.0,
                        event: format!("{infection_status:?}"),
                        count: *count as u32,
                    });
                }
            }
        },
    );

    context.track_periodic_value_change_counts::<Person, (Age,), SymptomStatus, _>(
        period,
        move |context, counter| {
            let t_upper = context.get_current_time();
            if t_upper >= 0.0 {
                for (stratum, count) in counter.iter() {
                    let (age, symptom_status) = stratum;
                    context.send_report(PersonPropertyIncidenceReport {
                        t_upper,
                        age: age.0.0,
                        event: format!("{symptom_status:?}"),
                        count: *count as u32,
                    });
                }
            }
        },
    );

    Ok(())
}
