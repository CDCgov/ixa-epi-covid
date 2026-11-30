use ixa::Context;

use ixa::prelude::*;

use crate::{
    ContextParametersExt,
    geography::Geography,
    intervention_manager::{
        AcceptsWorkMobilityCounty, AcceptsWorkMobilityState, Modifier, WorkCounty, WorkState,
    },
    itinerary_modifiers::{AcceptanceFunction, create_itinerary_transition_matrix},
    modifiers::ModifierKind,
    settings::{ContextSettingExt, Person, PersonId},
};

pub(crate) struct WorkplaceMobilityKind;

impl ModifierKind for WorkplaceMobilityKind {
    fn remove(&self, context: &mut Context, geography: Geography) {
        match geography {
            Geography::State(_) => {
                context.remove_itinerary_modifier(AcceptsWorkMobilityState(Some(geography)));
            }
            Geography::County(_) => {
                context.remove_itinerary_modifier(AcceptsWorkMobilityCounty(Some(geography)));
            }
        }
    }

    fn affected_people(&self, context: &mut Context, geography: Geography) -> Vec<PersonId> {
        match geography {
            Geography::State(code) => context
                .query_result_iterator(with!(Person, WorkState(Some(code))))
                .collect(),
            Geography::County(code) => context
                .query_result_iterator(with!(Person, WorkCounty(Some(code))))
                .collect(),
        }
    }

    fn register(
        &self,
        context: &mut Context,
        geography: Geography,
        acceptance: AcceptanceFunction,
    ) {
        let matrix = context
            .get_params()
            .default_modifiers
            .get(&Modifier::WorkplaceMobilityReduction)
            .expect("Modifier parameters not found")
            .get_itinerary_modifier()
            .expect("Itinerary modifiers incorrectly specified for workplace itinerary modifiers");
        let modifier = create_itinerary_transition_matrix(None, Some(matrix), Some(acceptance));
        match geography {
            Geography::State(_) => {
                context.setup_itinerary_modifier(
                    AcceptsWorkMobilityState(Some(geography)),
                    modifier,
                    true,
                );
            }
            Geography::County(_) => {
                context.setup_itinerary_modifier(
                    AcceptsWorkMobilityCounty(Some(geography)),
                    modifier,
                    true,
                );
            }
        }
    }
}
