use ixa::prelude::*;

use crate::{
    itinerary_modifiers::create_itinerary_transition_matrix,
    mobility::MobilityData,
    population_loader::Alive,
    settings::{ContextSettingExt, SETTING_COUNT, SettingCategory, SettingMembershipMethod},
};

pub trait ContextCommunityMobilityExt: PluginContext + ContextSettingExt {
    fn set_community_mobility(&mut self, mobility: MobilityData) {
        for (i, time) in mobility.times.iter().enumerate() {
            // the value is multiplied by negative 1 to make it positive
            let value = -mobility.values[i];
            self.add_plan(*time, move |context| {
                context.update_community_mobility(value);
            });
        }
    }
    fn update_community_mobility(&mut self, value: f64) {
        let mut activity_matrix = [[0.0; SETTING_COUNT]; SETTING_COUNT];
        activity_matrix[SettingCategory::Community][SettingCategory::Home] = value;
        let itinerary_transition_matrix =
            create_itinerary_transition_matrix(Some(activity_matrix), None, None);
        self.remove_itinerary_modifier(Alive(true), SettingMembershipMethod::None);
        self.setup_itinerary_modifier(
            Alive(true),
            itinerary_transition_matrix,
            SettingMembershipMethod::None,
        );
    }
}
impl ContextCommunityMobilityExt for Context {}

#[cfg(test)]
mod test {
    use super::*;
    use crate::Age;
    use crate::itinerary_manager::ContextItineraryModifierExt;
    use crate::parameters::{GlobalParams, Params, SettingProperties};
    use crate::settings::{Itinerary, Person, SettingCategory};
    use ixa::{HashMap, assert_almost_eq};

    fn setup() -> Context {
        let mut context = Context::new();
        let parameters = Params {
            settings_properties: HashMap::from_iter(
                [
                    (SettingCategory::Home, SettingProperties { alpha: 0.0 }),
                    (SettingCategory::School, SettingProperties { alpha: 0.0 }),
                    (SettingCategory::Work, SettingProperties { alpha: 0.0 }),
                    (SettingCategory::Community, SettingProperties { alpha: 0.0 }),
                ]
                .into_iter()
                .collect::<HashMap<_, _>>(),
            ),
            itinerary_ratios: HashMap::from_iter([
                (SettingCategory::Home, 0.25),
                (SettingCategory::School, 0.25),
                (SettingCategory::Work, 0.25),
                (SettingCategory::Community, 0.25),
            ]),
            ..Default::default()
        };
        context
            .set_global_property_value(GlobalParams, parameters)
            .unwrap();
        crate::settings::init(&mut context).unwrap();
        context
    }

    #[test]
    fn test_update_community_mobility() {
        let mut context = setup();
        let p1 = context.add_entity(with!(Person, Age(11))).unwrap();

        context.set_property(
            p1,
            Itinerary {
                setting_ids: [None, None, None, None],
                itinerary_ratios: [0.3, 0.0, 0.5, 0.2],
            },
        );
        context.update_community_mobility(0.2);
        for (actual, expected) in context
            .get_itinerary(p1)
            .iter()
            .zip([0.34, 0.0, 0.5, 0.16].iter())
        {
            assert_almost_eq!(*actual, *expected, 1e-6);
        }
        context.update_community_mobility(0.5);
        for (actual, expected) in context
            .get_itinerary(p1)
            .iter()
            .zip([0.4, 0.0, 0.5, 0.1].iter())
        {
            assert_almost_eq!(*actual, *expected, 1e-6);
        }
        context.update_community_mobility(0.0);
        for (actual, expected) in context
            .get_itinerary(p1)
            .iter()
            .zip([0.3, 0.0, 0.5, 0.2].iter())
        {
            assert_almost_eq!(*actual, *expected, 1e-6);
        }
        context.update_community_mobility(1.0);
        for (actual, expected) in context
            .get_itinerary(p1)
            .iter()
            .zip([0.5, 0.0, 0.5, 0.0].iter())
        {
            assert_almost_eq!(*actual, *expected, 1e-6);
        }
    }

    #[test]
    fn test_set_community_mobility() {
        let mut context = setup();
        let p1 = context.add_entity(with!(Person, Age(11))).unwrap();

        context.set_property(
            p1,
            Itinerary {
                setting_ids: [None, None, None, None],
                itinerary_ratios: [0.3, 0.0, 0.5, 0.2],
            },
        );

        let mobility_data: MobilityData = MobilityData {
            times: vec![1.0, 2.0, 3.0],
            dates: vec![
                "2024-06-01".to_owned(),
                "2024-06-02".to_owned(),
                "2024-06-03".to_owned(),
            ],
            values: vec![-0.4, -0.5, -0.1],
        };
        context.set_community_mobility(mobility_data);
        context.add_plan(1.0, move |context| {
            for (actual, expected) in context
                .get_itinerary(p1)
                .iter()
                .zip([0.38, 0.0, 0.5, 0.12].iter())
            {
                assert_almost_eq!(*actual, *expected, 1e-6);
            }
        });
        context.add_plan(2.0, move |context| {
            for (actual, expected) in context
                .get_itinerary(p1)
                .iter()
                .zip([0.4, 0.0, 0.5, 0.1].iter())
            {
                assert_almost_eq!(*actual, *expected, 1e-6);
            }
        });
        context.add_plan(3.0, move |context| {
            for (actual, expected) in context
                .get_itinerary(p1)
                .iter()
                .zip([0.32, 0.0, 0.5, 0.18].iter())
            {
                assert_almost_eq!(*actual, *expected, 1e-6);
            }
        });
        context.execute();
    }
}
