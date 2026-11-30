use crate::{
    geography::Geography, intervention_manager::Modifier, itinerary_modifiers::AcceptanceFunction,
    settings::PersonId,
};
use ixa::prelude::*;

mod community_mobility_modifier;
mod mask_modifier;
mod school_closure_modifier;
mod work_mobility_modifier;

use community_mobility_modifier::CommunityMobilityKind;
use mask_modifier::MaskMandateKind;
use school_closure_modifier::SchoolClosureKind;
use work_mobility_modifier::WorkplaceMobilityKind;

pub(crate) trait ModifierKind {
    fn remove(&self, context: &mut Context, geography: Geography);
    fn affected_people(&self, context: &mut Context, geography: Geography) -> Vec<PersonId>;
    fn register(&self, context: &mut Context, geography: Geography, acceptance: AcceptanceFunction);
}

impl Modifier {
    pub(crate) fn kind(self) -> &'static dyn ModifierKind {
        match self {
            Modifier::SchoolClosure => &SchoolClosureKind,
            Modifier::WorkplaceMobilityReduction => &WorkplaceMobilityKind,
            Modifier::CommunityMobilityReduction => &CommunityMobilityKind,
            Modifier::MaskMandate => &MaskMandateKind,
        }
    }
}
