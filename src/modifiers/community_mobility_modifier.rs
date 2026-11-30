use ixa::Context;
use ixa::prelude::*;

use crate::{
    ContextParametersExt,
    geography::Geography,
    intervention_manager::{
        AcceptsCommunityMobilityCounty, AcceptsCommunityMobilityState, HomeCounty, HomeState,
        Modifier,
    },
    itinerary_modifiers::{AcceptanceFunction, create_itinerary_transition_matrix},
    modifiers::ModifierKind,
    settings::{ContextSettingExt, Person, PersonId},
};

pub(crate) struct CommunityMobilityKind;

impl ModifierKind for CommunityMobilityKind {
    fn remove(&self, context: &mut Context, geography: Geography) {
        match geography {
            Geography::State(_) => {
                context.remove_itinerary_modifier(AcceptsCommunityMobilityState(Some(geography)));
            }
            Geography::County(_) => {
                context.remove_itinerary_modifier(AcceptsCommunityMobilityCounty(Some(geography)));
            }
        }
    }

    fn affected_people(&self, context: &mut Context, geography: Geography) -> Vec<PersonId> {
        match geography {
            Geography::State(code) => context
                .query_result_iterator(with!(Person, HomeState(Some(code))))
                .collect(),
            Geography::County(code) => context
                .query_result_iterator(with!(Person, HomeCounty(Some(code))))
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
            .get(&Modifier::CommunityMobilityReduction)
            .expect("Modifier parameters not found")
            .get_itinerary_modifier()
            .expect("Itinerary modifiers incorrectly specified for community itinerary modifiers");
        let modifier = create_itinerary_transition_matrix(Some(matrix), None, Some(acceptance));
        match geography {
            Geography::State(_) => {
                context.setup_itinerary_modifier(
                    AcceptsCommunityMobilityState(Some(geography)),
                    modifier,
                    true,
                );
            }
            Geography::County(_) => {
                context.setup_itinerary_modifier(
                    AcceptsCommunityMobilityCounty(Some(geography)),
                    modifier,
                    true,
                );
            }
        }
    }
}
