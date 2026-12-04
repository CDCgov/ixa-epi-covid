use ixa::prelude::*;

use crate::{itinerary_modifiers::create_itinerary_transition_matrix, mobility::MobilityData, population_loader::Alive, settings::{ContextSettingExt, SETTING_COUNT, SettingCategory}};

pub trait ContextCommunityMobilityExt: PluginContext + ContextSettingExt{
    fn set_community_mobility(&mut self, mobility: MobilityData) {
        for (i, time) in mobility.times.iter().enumerate() {
            let value = mobility.values[i];
            self.add_plan(*time, move |context| {
                context.update_community_mobility(value);
            });
        }
    }

    fn update_community_mobility(&mut self, value: f64){
        let mut activity_matrix = [[0.0; SETTING_COUNT]; SETTING_COUNT];
        activity_matrix[SettingCategory::Community][SettingCategory::Home] = -1.0 *value;
        println!("Activity matrix updated with value at time {}: {:?}", self.get_current_time(), activity_matrix);
        let itinerary_transition_matrix = create_itinerary_transition_matrix(Some(activity_matrix), None, None);
        self.remove_itinerary_modifier(Alive(true));
        self.setup_itinerary_modifier(Alive(true), itinerary_transition_matrix, false);
    }
}
impl ContextCommunityMobilityExt for Context {}

