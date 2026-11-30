use ixa::Context;

use ixa::prelude::*;

use crate::{
    ContextParametersExt,
    geography::Geography,
    intervention_manager::{
        AcceptsMaskMandateCounty, AcceptsMaskMandateState, HomeCounty, HomeState, Modifier,
    },
    itinerary_modifiers::AcceptanceFunction,
    modifiers::ModifierKind,
    settings::{ContextSettingExt, Person, PersonId},
    transmission_modifier_manager::ContextTransmissionModifierExt,
};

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
