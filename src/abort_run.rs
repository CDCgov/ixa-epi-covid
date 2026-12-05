use ixa::IxaEvent;
use ixa::prelude::*;
use ixa::triggers::{ContextTriggersExt, PropertyChangeTrigger, TriggerCriterion};

use crate::disease::Person;
use crate::parameters::{ContextParametersExt, Params};
use crate::symptoms::SymptomStatus;

#[derive(IxaEvent, Debug)]
struct FirstDeathEvent;

pub fn init(context: &mut Context) {
    let &Params {
        first_death_terminates_run,
        ..
    } = context.get_params();

    if first_death_terminates_run {
        context.register_trigger(
            PropertyChangeTrigger::<Person, SymptomStatus>::to(SymptomStatus::Dead)
                .once()
                .emit_value(FirstDeathEvent),
        );
        context.subscribe_to_event(|context, _event: FirstDeathEvent| {
            context.add_plan(context.get_current_time() + 1.0, |ctx| {
                ctx.shutdown();
            });
        });
    }
}
