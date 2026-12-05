use ixa::prelude::*;
use serde::{Deserialize, Serialize};

use crate::disease::{Age, InfectionStatus, Person};
use crate::error::ModelError;
use crate::reports::init_periodic_property_count_report;
use crate::symptoms::SymptomStatus;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct PersonPropertyReport {
    t: f64,
    age: u8,
    infection_status: InfectionStatus,
    symptom_status: SymptomStatus,
    count: usize,
}

define_report!(PersonPropertyReport);
define_multi_property!(Person, (Age, InfectionStatus, SymptomStatus));

pub fn init(context: &mut Context, file_name: &str, period: f64) -> Result<(), ModelError> {
    init_periodic_property_count_report::<(Age, InfectionStatus, SymptomStatus), _, _>(
        context,
        file_name,
        period,
        |t, (age, infection_status, symptom_status), count| PersonPropertyReport {
            t,
            age: age.0,
            infection_status,
            symptom_status,
            count,
        },
    )
}
