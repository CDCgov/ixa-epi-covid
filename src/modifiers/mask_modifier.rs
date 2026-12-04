use ixa::{Context, impl_derived_property};
use ixa::prelude::*;
use serde::Serialize;

use crate::{
    ContextParametersExt,
    geography::{GeographyDiscriminants, Geography},
    intervention_manager::{
        AcceptsIntervention, HomeCounty, HomeState, Modifier,
    },
    itinerary_modifiers::AcceptanceFunction,
    modifiers::ModifierKind,
    settings::{ContextSettingExt, Person, PersonId},
    transmission_modifier_manager::ContextTransmissionModifierExt,
};


#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Hash)]
pub struct AcceptsMaskMandateState(pub Option<Geography>);
impl_derived_property!(
    AcceptsMaskMandateState,
    Person,
    [AcceptsIntervention, HomeState],
    [],
    |accepts, home_state| {
        AcceptsMaskMandateState(accepts.0[GeographyDiscriminants::State][Modifier::MaskMandate])
    }
);

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Hash)]
pub struct AcceptsMaskMandateCounty(pub Option<Geography>);
impl_derived_property!(
    AcceptsMaskMandateCounty,
    Person,
    [AcceptsIntervention, HomeCounty],
    [],
    |accepts, home_county| {
        AcceptsMaskMandateCounty(accepts.0[GeographyDiscriminants::County][Modifier::MaskMandate])
    }
);



pub(crate) struct MaskMandateKind;

impl ModifierKind for MaskMandateKind {
    fn remove(&self, context: &mut Context, geography: Geography) {
        match geography {
            Geography::State(_) => {
                context.remove_itinerary_modifier(AcceptsMaskMandateState(Some(geography)));
            }
            Geography::County(_) => {
                context.remove_itinerary_modifier(AcceptsMaskMandateCounty(Some(geography)));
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
        let mut modifier = context
            .get_params()
            .default_modifiers
            .get(&Modifier::MaskMandate)
            .expect("Modifier parameters not found")
            .get_transmission_modifier()
            .expect("Transmission modifiers incorrectly specified for MaskMandate modifiers");

        modifier.acceptance_function = Some(acceptance);

        match geography {
            Geography::State(_) => {
                context
                    .register_transmission_modifier([(
                        AcceptsMaskMandateState(Some(geography)),
                        modifier,
                    )])
                    .unwrap();
            }
            Geography::County(_) => {
                context
                    .register_transmission_modifier([(
                        AcceptsMaskMandateCounty(Some(geography)),
                        modifier,
                    )])
                    .unwrap();
            }
        }
    }
}
