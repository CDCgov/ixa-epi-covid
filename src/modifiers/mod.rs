use crate::{
    geography::Geography, intervention_manager::Modifier, itinerary_modifiers::AcceptanceFunction,
    settings::PersonId,
};
use ixa::prelude::*;

mod community_mobility_modifier;
mod isolation_guidance_modifier;
mod mask_modifier;
mod school_closure_modifier;
mod work_mobility_modifier;

use community_mobility_modifier::CommunityMobilityKind;
use isolation_guidance_modifier::IsolationGuidanceKind;
use mask_modifier::MaskMandateKind;
use school_closure_modifier::SchoolClosureKind;
use work_mobility_modifier::WorkplaceMobilityKind;

pub(crate) use community_mobility_modifier::{
    AcceptsCommunityMobilityCounty, AcceptsCommunityMobilityState,
};
pub(crate) use isolation_guidance_modifier::{AcceptsAndIsolatesCounty, AcceptsAndIsolatesState};
pub(crate) use mask_modifier::{AcceptsMaskMandateCounty, AcceptsMaskMandateState};
pub(crate) use school_closure_modifier::{AcceptsSchoolClosureCounty, AcceptsSchoolClosureState};
pub(crate) use work_mobility_modifier::{AcceptsWorkMobilityCounty, AcceptsWorkMobilityState};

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
            Modifier::IsolationGuidance => &IsolationGuidanceKind,
        }
    }
}
