use ixa::{ExecutionPhase, prelude::*};
use serde::{Deserialize, Serialize};

use crate::disease::Person;
use crate::error::ModelError;
use crate::symptoms::SymptomStatus;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct AggregatedDeathsIncidenceReport {
    t_upper: f64,
    deaths: u32,
}

define_report!(AggregatedDeathsIncidenceReport);

#[derive(Default)]
struct DeathReportData {
    deaths: u32,
}

define_data_plugin!(
    DeathReportDataPlugin,
    DeathReportData,
    DeathReportData::default()
);

pub fn init(context: &mut Context, file_name: &str, period: f64) -> Result<(), ModelError> {
    context.add_report::<AggregatedDeathsIncidenceReport>(file_name)?;

    context.subscribe_to_event::<PropertyChangeEvent<Person, SymptomStatus>>(|context, event| {
        if event.current == SymptomStatus::Dead {
            context.get_data_mut(DeathReportDataPlugin).deaths += 1;
        }
    });

    context.add_periodic_plan_with_phase(
        period,
        move |context: &mut Context| {
            let deaths = context.get_data(DeathReportDataPlugin).deaths;
            context.send_report(AggregatedDeathsIncidenceReport {
                t_upper: context.get_current_time(),
                deaths,
            });
            context.get_data_mut(DeathReportDataPlugin).deaths = 0;
        },
        ExecutionPhase::Last,
    );

    Ok(())
}
