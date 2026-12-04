use ixa::Context;
use ixa::impl_derived_property;
use ixa::prelude::*;
use serde::Serialize;

use crate::settings::SettingMembershipMethod;
use crate::{
    ContextParametersExt,
    geography::{Geography, GeographyDiscriminants},
    intervention_manager::{AcceptsIntervention, HomeCounty, HomeState, Modifier},
    itinerary_modifiers::{AcceptanceFunction, create_itinerary_transition_matrix},
    modifiers::ModifierKind,
    settings::{ContextSettingExt, Person, PersonId},
};

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Hash)]
pub struct AcceptsCommunityMobilityState(pub Option<Geography>);
impl_derived_property!(
    AcceptsCommunityMobilityState,
    Person,
    [AcceptsIntervention, HomeState],
    [],
    |accepts, home_state| {
        AcceptsCommunityMobilityState(
            accepts.0[GeographyDiscriminants::State][Modifier::CommunityMobilityReduction],
        )
    }
);

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Hash)]
pub struct AcceptsCommunityMobilityCounty(pub Option<Geography>);
impl_derived_property!(
    AcceptsCommunityMobilityCounty,
    Person,
    [AcceptsIntervention, HomeCounty],
    [],
    |accepts, home_county| {
        AcceptsCommunityMobilityCounty(
            accepts.0[GeographyDiscriminants::County][Modifier::CommunityMobilityReduction],
        )
    }
);

pub(crate) struct CommunityMobilityKind;

impl ModifierKind for CommunityMobilityKind {
    fn remove(&self, context: &mut Context, geography: Geography) {
        match geography {
            Geography::State(_) => {
                context.remove_itinerary_modifier(
                    AcceptsCommunityMobilityState(Some(geography)),
                    SettingMembershipMethod::Static,
                );
            }
            Geography::County(_) => {
                context.remove_itinerary_modifier(
                    AcceptsCommunityMobilityCounty(Some(geography)),
                    SettingMembershipMethod::Static,
                );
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
                    SettingMembershipMethod::Static,
                );
            }
            Geography::County(_) => {
                context.setup_itinerary_modifier(
                    AcceptsCommunityMobilityCounty(Some(geography)),
                    modifier,
                    SettingMembershipMethod::Static,
                );
            }
        }
    }
}
