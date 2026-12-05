use ixa::{ExecutionPhase, prelude::*};
use serde::{Deserialize, Serialize};

use crate::disease::Person;
use crate::error::ModelError;
use crate::symptoms::HospitalizationStatus;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct CurrentHospitalizationsReport {
    t_upper: f64,
    current_hospitalizations: f64,
}

define_report!(CurrentHospitalizationsReport);

#[derive(Default)]
struct HospitalizationReportData {
    hospitalizations: usize,
}

define_data_plugin!(
    HospitalizationReportDataPlugin,
    HospitalizationReportData,
    HospitalizationReportData::default()
);

pub fn init(context: &mut Context, file_name: &str, period: f64) -> Result<(), ModelError> {
    context.add_report::<CurrentHospitalizationsReport>(file_name)?;

    context.subscribe_to_event::<PropertyChangeEvent<Person, HospitalizationStatus>>(
        |context, event| {
            let data = context.get_data_mut(HospitalizationReportDataPlugin);
            if event.current == HospitalizationStatus::Hospitalized {
                data.hospitalizations += 1;
            }
            if event.previous == HospitalizationStatus::Hospitalized && data.hospitalizations > 0 {
                data.hospitalizations -= 1;
            }
        },
    );

    context.add_periodic_plan_with_phase(
        period,
        move |context: &mut Context| {
            let current_hospitalizations = context
                .get_data(HospitalizationReportDataPlugin)
                .hospitalizations as f64;
            context.send_report(CurrentHospitalizationsReport {
                t_upper: context.get_current_time(),
                current_hospitalizations,
            });
        },
        ExecutionPhase::Last,
    );

    Ok(())
}
