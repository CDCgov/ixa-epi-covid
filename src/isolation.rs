use ixa::prelude::*;
use serde::{Deserialize, Serialize};

use crate::disease::{Person, PersonId};
use crate::error::ModelError;
use crate::parameters::{ContextParametersExt, Params};
use crate::symptoms::{PresenceOfSymptoms, SymptomData};

define_property!(
    struct EligibleForIsolation(pub bool),
    Person,
    default_const = EligibleForIsolation(false)
);

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq)]
pub struct TimeBasedIsolationGuidance {
    pub post_symptoms_isolation_duration: f64,
    pub minimum_isolation_duration: f64,
    pub delay_symptoms_to_isolation: f64,
}

fn plan_isolation_eligibility(
    context: &mut Context,
    person: PersonId,
    guidance: TimeBasedIsolationGuidance,
) {
    let start_time = context.get_current_time() + guidance.delay_symptoms_to_isolation;
    context.add_plan(start_time, move |ctx| {
        if ctx.get_property::<Person, PresenceOfSymptoms>(person).0 {
            ctx.set_property(person, EligibleForIsolation(true));
        }
    });
}

fn plan_end_isolation_eligibility(
    context: &mut Context,
    person: PersonId,
    guidance: TimeBasedIsolationGuidance,
) {
    match context.get_property::<Person, SymptomData>(person) {
        SymptomData::Dead { .. } => {
            context.set_property(person, EligibleForIsolation(false));
        }
        SymptomData::Resolved {
            mild_time,
            resolved_time,
            ..
        } => {
            let end_time = f64::max(
                mild_time + guidance.minimum_isolation_duration,
                resolved_time + guidance.post_symptoms_isolation_duration,
            );
            context.add_plan(end_time, move |ctx| {
                ctx.set_property(person, EligibleForIsolation(false));
            });
        }
        _ => {}
    }
}

pub fn init(context: &mut Context) -> Result<(), ModelError> {
    let Params {
        policies,
        interventions,
        ..
    } = context.get_params();

    let Some(guidance) = interventions
        .iter()
        .find_map(|intervention| policies.get(&intervention.policy)?.isolation)
    else {
        return Ok(());
    };

    context.subscribe_to_event(
        move |context, event: PropertyChangeEvent<Person, PresenceOfSymptoms>| {
            if event.current.0 {
                plan_isolation_eligibility(context, event.entity_id, guidance);
            } else if event.previous.0 {
                plan_end_isolation_eligibility(context, event.entity_id, guidance);
            }
        },
    );

    Ok(())
}
