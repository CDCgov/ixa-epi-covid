use ixa::Context;
use ixa::impl_derived_property;
use ixa::prelude::*;
use serde::Serialize;

use crate::geography::GeographyDiscriminants;
use crate::intervention_manager::AcceptsIntervention;
use crate::settings::SettingMembershipMethod;
use crate::{
    ContextParametersExt,
    geography::Geography,
    intervention_manager::{Modifier, SchoolCounty, SchoolState},
    itinerary_modifiers::{AcceptanceFunction, create_itinerary_transition_matrix},
    modifiers::ModifierKind,
    settings::{ContextSettingExt, Person, PersonId},
};

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Hash)]
pub(crate) struct AcceptsSchoolClosureState(pub Option<Geography>);
impl_derived_property!(
    AcceptsSchoolClosureState,
    Person,
    [AcceptsIntervention],
    [],
    |accepts| {
        AcceptsSchoolClosureState(accepts.0[GeographyDiscriminants::State][Modifier::SchoolClosure])
    }
);

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Hash)]
pub struct AcceptsSchoolClosureCounty(pub Option<Geography>);
impl_derived_property!(
    AcceptsSchoolClosureCounty,
    Person,
    [AcceptsIntervention],
    [],
    |accepts| {
        AcceptsSchoolClosureCounty(
            accepts.0[GeographyDiscriminants::County][Modifier::SchoolClosure],
        )
    }
);

pub(crate) struct SchoolClosureKind;

impl ModifierKind for SchoolClosureKind {
    fn remove(&self, context: &mut Context, geography: Geography) {
        match geography {
            Geography::State(_) => {
                context.remove_itinerary_modifier(
                    AcceptsSchoolClosureState(Some(geography)),
                    SettingMembershipMethod::None,
                );
            }
            Geography::County(_) => {
                context.remove_itinerary_modifier(
                    AcceptsSchoolClosureCounty(Some(geography)),
                    SettingMembershipMethod::None,
                );
            }
        }
    }

    fn affected_people(&self, context: &mut Context, geography: Geography) -> Vec<PersonId> {
        match geography {
            Geography::County(code) => context
                .query_result_iterator(with!(Person, SchoolCounty(Some(code))))
                .collect(),
            Geography::State(code) => context
                .query_result_iterator(with!(Person, SchoolState(Some(code))))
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
            .get(&Modifier::SchoolClosure)
            .expect("Modifier parameters not found")
            .get_itinerary_modifier()
            .expect("Itinerary modifiers incorrectly specified for school closures");
        let modifier = create_itinerary_transition_matrix(None, Some(matrix), Some(acceptance));
        match geography {
            Geography::State(_) => {
                context.setup_itinerary_modifier(
                    AcceptsSchoolClosureState(Some(geography)),
                    modifier,
                    SettingMembershipMethod::None,
                );
            }
            Geography::County(_) => {
                context.setup_itinerary_modifier(
                    AcceptsSchoolClosureCounty(Some(geography)),
                    modifier,
                    SettingMembershipMethod::None,
                );
            }
        }
    }
}
