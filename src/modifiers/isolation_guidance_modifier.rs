use std::rc::Rc;

use ixa::Context;
use ixa::impl_derived_property;
use ixa::prelude::*;
use serde::Serialize;

use crate::geography::GeographyDiscriminants;
use crate::intervention_manager::AcceptsIntervention;
use crate::intervention_manager::HomeCounty;
use crate::intervention_manager::HomeState;
use crate::isolation_guidance::EligibleForIsolation;
use crate::settings::SettingMembershipMethod;
use crate::transmission_modifier_manager::ContextTransmissionModifierExt;
use crate::{
    ContextParametersExt,
    geography::Geography,
    intervention_manager::Modifier,
    itinerary_modifiers::{AcceptanceFunction, create_itinerary_transition_matrix},
    modifiers::ModifierKind,
    settings::{ContextSettingExt, Person, PersonId},
};

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Hash)]
pub struct AcceptsAndIsolatesState(pub Option<Geography>);
impl_derived_property!(
    AcceptsAndIsolatesState,
    Person,
    [AcceptsIntervention, EligibleForIsolation],
    [],
    |accepts, isolation_status| {
        AcceptsAndIsolatesState(
            if accepts.0[GeographyDiscriminants::State][Modifier::IsolationGuidance].is_some()
                && isolation_status.0
            {
                accepts.0[GeographyDiscriminants::State][Modifier::IsolationGuidance]
            } else {
                None
            },
        )
    }
);

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Hash)]
pub struct AcceptsAndIsolatesCounty(pub Option<Geography>);
impl_derived_property!(
    AcceptsAndIsolatesCounty,
    Person,
    [AcceptsIntervention, EligibleForIsolation],
    [],
    |accepts, isolation_status| {
        AcceptsAndIsolatesCounty(
            if accepts.0[GeographyDiscriminants::County][Modifier::IsolationGuidance].is_some()
                && isolation_status.0
            {
                accepts.0[GeographyDiscriminants::County][Modifier::IsolationGuidance]
            } else {
                None
            },
        )
    }
);

pub(crate) struct IsolationGuidanceKind;

impl ModifierKind for IsolationGuidanceKind {
    fn remove(&self, context: &mut Context, geography: Geography) {
        match geography {
            Geography::State(_) => {
                context.remove_itinerary_modifier(
                    AcceptsAndIsolatesState(Some(geography)),
                    SettingMembershipMethod::EventDriven,
                );
                context.remove_transmission_modifier(AcceptsAndIsolatesState(Some(geography)));
            }
            Geography::County(_) => {
                context.remove_itinerary_modifier(
                    AcceptsAndIsolatesCounty(Some(geography)),
                    SettingMembershipMethod::EventDriven,
                );
                context.remove_transmission_modifier(AcceptsAndIsolatesCounty(Some(geography)));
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
        let shared = Rc::new(acceptance);
        let for_itinerary = Rc::clone(&shared);
        let for_transmission = shared;

        let itinerary_acceptance: AcceptanceFunction =
            Box::new(move |context, person| for_itinerary(context, person));
        let transmission_acceptance: AcceptanceFunction =
            Box::new(move |context, person| for_transmission(context, person));
        let (matrix, mut transmission_mod) = context
            .get_params()
            .default_modifiers
            .get(&Modifier::IsolationGuidance)
            .expect("Modifier parameters not found for isolation guidance")
            .get_isolation_guidance_modifiers()
            .expect("Isolation guidance modifiers incorrectly specified");
        transmission_mod.acceptance_function = Some(transmission_acceptance);

        let itinerary_mod =
            create_itinerary_transition_matrix(Some(matrix), None, Some(itinerary_acceptance));

        match geography {
            Geography::State(_) => {
                context.setup_itinerary_modifier(
                    AcceptsAndIsolatesState(Some(geography)),
                    itinerary_mod,
                    SettingMembershipMethod::EventDriven,
                );
                context
                    .register_transmission_modifier([(
                        AcceptsAndIsolatesState(Some(geography)),
                        transmission_mod,
                    )])
                    .unwrap();
            }
            Geography::County(_) => {
                context.setup_itinerary_modifier(
                    AcceptsAndIsolatesCounty(Some(geography)),
                    itinerary_mod,
                    SettingMembershipMethod::EventDriven,
                );
                context
                    .register_transmission_modifier([(
                        AcceptsAndIsolatesCounty(Some(geography)),
                        transmission_mod,
                    )])
                    .unwrap();
            }
        }
    }
}
