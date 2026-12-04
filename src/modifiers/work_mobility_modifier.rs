use ixa::Context;

use ixa::impl_derived_property;
use ixa::prelude::*;
use serde::Serialize;

use crate::settings::SettingMembershipMethod;
use crate::{
    ContextParametersExt,
    geography::{Geography, GeographyDiscriminants},
    intervention_manager::{AcceptsIntervention, Modifier, WorkCounty, WorkState},
    itinerary_modifiers::{AcceptanceFunction, create_itinerary_transition_matrix},
    modifiers::ModifierKind,
    settings::{ContextSettingExt, Person, PersonId},
};

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Hash)]
pub struct AcceptsWorkMobilityState(pub Option<Geography>);
impl_derived_property!(
    AcceptsWorkMobilityState,
    Person,
    [AcceptsIntervention, WorkState],
    [],
    |accepts, work_state| {
        AcceptsWorkMobilityState(
            accepts.0[GeographyDiscriminants::State][Modifier::WorkplaceMobilityReduction],
        )
    }
);

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Hash)]
pub struct AcceptsWorkMobilityCounty(pub Option<Geography>);
impl_derived_property!(
    AcceptsWorkMobilityCounty,
    Person,
    [AcceptsIntervention, WorkCounty],
    [],
    |accepts, work_county| {
        AcceptsWorkMobilityCounty(
            accepts.0[GeographyDiscriminants::County][Modifier::WorkplaceMobilityReduction],
        )
    }
);

pub(crate) struct WorkplaceMobilityKind;

impl ModifierKind for WorkplaceMobilityKind {
    fn remove(&self, context: &mut Context, geography: Geography) {
        match geography {
            Geography::State(_) => {
                context.remove_itinerary_modifier(
                    AcceptsWorkMobilityState(Some(geography)),
                    SettingMembershipMethod::Static,
                );
            }
            Geography::County(_) => {
                context.remove_itinerary_modifier(
                    AcceptsWorkMobilityCounty(Some(geography)),
                    SettingMembershipMethod::Static,
                );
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
                    SettingMembershipMethod::Static,
                );
            }
            Geography::County(_) => {
                context.setup_itinerary_modifier(
                    AcceptsWorkMobilityCounty(Some(geography)),
                    modifier,
                    SettingMembershipMethod::Static,
                );
            }
        }
    }
}
