use ixa::prelude::*;
use ixa::profiling::open_span;
use serde::{Deserialize, Serialize};

use crate::disease::{PersonId, TransmissionEvent, setting_code_for_group};
use crate::error::ModelError;

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct TransmissionReport {
    time: f64,
    target_id: PersonId,
    infected_by: Option<PersonId>,
    infection_setting_id: Option<String>,
}

define_report!(TransmissionReport);

pub fn init(context: &mut Context, file_name: &str) -> Result<(), ModelError> {
    context.add_report::<TransmissionReport>(file_name)?;
    context.subscribe_to_event(|context, event: TransmissionEvent| {
        let _span = open_span("transmission_report");
        if event.infector.is_some() {
            let infection_setting_id = event
                .setting_group
                .and_then(|group| setting_code_for_group(context, group))
                .map(|code| code.0.to_report_string());
            context.send_report(TransmissionReport {
                time: context.get_current_time(),
                target_id: event.infectee,
                infected_by: event.infector,
                infection_setting_id,
            });
        }
    });
    Ok(())
}
