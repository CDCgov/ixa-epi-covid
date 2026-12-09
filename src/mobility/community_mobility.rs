use ixa::{calendar::Date, prelude::*};

use crate::{
    itinerary_modifiers::create_itinerary_transition_matrix,
    mobility::MobilityData,
    population_loader::Alive,
    settings::{ContextSettingExt, SETTING_COUNT, SettingCategory, SettingMembershipMethod},
};

pub trait ContextCommunityMobilityExt: PluginContext + ContextSettingExt {
    fn set_community_mobility(&mut self, mobility: MobilityData, start_date: Date) {
        let updates = mobility.dates.into_iter().zip(mobility.values);
        self.schedule_next_mobility(updates, start_date);
    }

    fn schedule_next_mobility(
        &mut self,
        mut updates: impl Iterator<Item = (Date, f64)> + 'static,
        start_date: Date,
    ) {
        if let Some((date, value)) = updates.next() {
            self.add_plan(start_date.days_until(date) as f64, move |context| {
                context.update_community_mobility(value);
                context.schedule_next_mobility(updates, start_date);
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
    use crate::itinerary_manager::ContextItineraryModifierExt;
    use crate::parameters::{GlobalParams, Params, SettingProperties};
    use crate::pop_reader::parser::parse_fips_school_id;
    use crate::school_calendar::{SchoolCalendarModifier, SchoolCalendarModifierType};
    use crate::settings::{Itinerary, Person, SettingCategory, SettingCode};
    use crate::{Age, school_calendar};
    use ixa::{ExecutionPhase, HashMap, assert_almost_eq};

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
            school_calendar: vec![SchoolCalendarModifier {
                modifier: SchoolCalendarModifierType::Weekend,
                activates_at: 3.0,
                prop_school_time_to_home: 0.5,
                prop_school_time_to_comm: 0.5,
                deactivates_at: None,
            }],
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
            dates: vec![
                Date::new(2020, 1, 1).unwrap(),
                Date::new(2020, 1, 2).unwrap(),
                Date::new(2020, 1, 3).unwrap(),
                Date::new(2020, 1, 4).unwrap(),
            ],
            values: vec![0.0, 0.4, 0.5, 0.1],
        };
        context.set_community_mobility(mobility_data, Date::new(2020, 1, 1).unwrap());
        context.add_plan_with_phase(
            1.0,
            move |context| {
                for (actual, expected) in context
                    .get_itinerary(p1)
                    .iter()
                    .zip([0.38, 0.0, 0.5, 0.12].iter())
                {
                    assert_almost_eq!(*actual, *expected, 1e-6);
                }
            },
            ExecutionPhase::Last,
        );
        context.add_plan_with_phase(
            2.0,
            move |context| {
                for (actual, expected) in context
                    .get_itinerary(p1)
                    .iter()
                    .zip([0.4, 0.0, 0.5, 0.1].iter())
                {
                    assert_almost_eq!(*actual, *expected, 1e-6);
                }
            },
            ExecutionPhase::Last,
        );
        context.add_plan_with_phase(
            3.0,
            move |context| {
                for (actual, expected) in context
                    .get_itinerary(p1)
                    .iter()
                    .zip([0.32, 0.0, 0.5, 0.18].iter())
                {
                    assert_almost_eq!(*actual, *expected, 1e-6);
                }
            },
            ExecutionPhase::Last,
        );
        context.execute();
    }

    #[test]
    fn test_community_mobility_and_weekends() {
        let mut context = setup();
        let p1 = context.add_entity(with!(Person, Age(11))).unwrap();
        let school_id = SettingCode(parse_fips_school_id(b"16037960200002").unwrap().1);
        context.set_property(
            p1,
            Itinerary {
                setting_ids: [None, None, Some(school_id), None],
                itinerary_ratios: [0.3, 0.0, 0.5, 0.2],
            },
        );

        let mobility_data: MobilityData = MobilityData {
            dates: vec![
                Date::new(2020, 1, 1).unwrap(),
                Date::new(2020, 1, 2).unwrap(),
                Date::new(2020, 1, 3).unwrap(),
                Date::new(2020, 1, 4).unwrap(),
                Date::new(2020, 1, 5).unwrap(),
                Date::new(2020, 1, 6).unwrap(),
                Date::new(2020, 1, 7).unwrap(),
            ],
            values: vec![0.0, 0.5, 0.5, 0.5, 0.5, 0.5, 0.5],
        };
        context.set_community_mobility(mobility_data, Date::new(2020, 1, 1).unwrap());
        school_calendar::init(&mut context);
        context.add_plan_with_phase(
            1.0,
            move |context| {
                for (actual, expected) in context
                    .get_itinerary(p1)
                    .iter()
                    .zip([0.4, 0.0, 0.5, 0.1].iter())
                {
                    assert_almost_eq!(*actual, *expected, 1e-6);
                }
            },
            ExecutionPhase::Last,
        );
        context.add_plan_with_phase(
            2.0,
            move |context| {
                for (actual, expected) in context
                    .get_itinerary(p1)
                    .iter()
                    .zip([0.4, 0.0, 0.5, 0.1].iter())
                {
                    assert_almost_eq!(*actual, *expected, 1e-6);
                }
            },
            ExecutionPhase::Last,
        );
        context.add_plan_with_phase(
            3.0,
            move |context| {
                // weekend is also active
                // weekends move 50% of time in school to home and 50% to the community
                // the community mobility will move 50% of 0.1 and 50% of the 0.25 added to community
                // from the weekends
                for (actual, expected) in context
                    .get_itinerary(p1)
                    .iter()
                    .zip([0.775, 0.0, 0.0, 0.225].iter())
                {
                    assert_almost_eq!(*actual, *expected, 1e-6);
                }
            },
            ExecutionPhase::Last,
        );
        context.add_plan_with_phase(
            4.0,
            move |context| {
                // weekend is also active
                // weekends move 50% of time in school to home and 50% to the community
                // the community mobility will move 50% of 0.1 and 50% of the 0.25 added to community
                // from the weekends
                for (actual, expected) in context
                    .get_itinerary(p1)
                    .iter()
                    .zip([0.775, 0.0, 0.0, 0.225].iter())
                {
                    assert_almost_eq!(*actual, *expected, 1e-6);
                }
            },
            ExecutionPhase::Last,
        );
        context.add_plan_with_phase(
            5.0,
            move |context| {
                for (actual, expected) in context
                    .get_itinerary(p1)
                    .iter()
                    .zip([0.4, 0.0, 0.5, 0.1].iter())
                {
                    assert_almost_eq!(*actual, *expected, 1e-6);
                }
            },
            ExecutionPhase::Last,
        );
        context.add_plan_with_phase(
            6.0,
            move |context| {
                for (actual, expected) in context
                    .get_itinerary(p1)
                    .iter()
                    .zip([0.4, 0.0, 0.5, 0.1].iter())
                {
                    assert_almost_eq!(*actual, *expected, 1e-6);
                }
            },
            ExecutionPhase::Last,
        );
        context.add_plan_with_phase(
            7.0,
            move |context| {
                for (actual, expected) in context
                    .get_itinerary(p1)
                    .iter()
                    .zip([0.4, 0.0, 0.5, 0.1].iter())
                {
                    assert_almost_eq!(*actual, *expected, 1e-6);
                }
            },
            ExecutionPhase::Last,
        );
        context.execute();
    }
}
