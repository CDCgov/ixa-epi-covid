use ixa::{impl_derived_property, prelude::*};
use serde::Serialize;

use crate::{
    itinerary_modifiers::create_itinerary_transition_matrix,
    mobility::MobilityData,
    population_loader::WorkId,
    settings::{
        ContextSettingExt, Person, SETTING_COUNT, SettingCategory, SettingMembershipMethod,
    },
};

define_rng!(WorkplaceMobilityRng);

// if true the person is going to work
// if false the person is not going to work
#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Hash)]
pub struct WorkplaceMobility(pub bool);
impl_property!(
    WorkplaceMobility,
    Person,
    default_const = WorkplaceMobility(true)
);

#[derive(Debug, PartialEq, Eq, Clone, Copy, Serialize, Hash)]
pub struct HasWorkplace(pub bool);
impl_derived_property!(HasWorkplace, Person, [WorkId], [], |work_id| {
    HasWorkplace(work_id.0.is_some())
});

#[derive(Default)]
pub struct WorkplaceMobilityData {
    working_population: u32,
}

impl WorkplaceMobilityData {
    pub fn new() -> Self {
        Self {
            working_population: 0,
        }
    }

    pub fn set_working_population(&mut self, working_population: u32) {
        self.working_population = working_population;
    }

    pub fn get_working_population(&self) -> u32 {
        self.working_population
    }
}

define_data_plugin!(
    WorkplaceMobilityDataPlugin,
    WorkplaceMobilityData,
    |context| {
        let mut workplace_mobility_data = WorkplaceMobilityData::default();
        let has_workplace_count =
            context.query_entity_count(with!(Person, HasWorkplace(true))) as u32;
        workplace_mobility_data.set_working_population(has_workplace_count);
        workplace_mobility_data
    }
);

pub trait ContextWorkplaceMobilityExt: PluginContext + ContextSettingExt {
    fn set_workplace_mobility(&mut self, mobility: MobilityData) {
        let mut activity_matrix = [[0.0; SETTING_COUNT]; SETTING_COUNT];
        activity_matrix[SettingCategory::Work][SettingCategory::Home] = 1.0;
        let itinerary_transition_matrix =
            create_itinerary_transition_matrix(Some(activity_matrix), None, None);
        self.setup_itinerary_modifier(
            WorkplaceMobility(false),
            itinerary_transition_matrix,
            SettingMembershipMethod::EventDriven,
        );

        for (i, time) in mobility.times.iter().enumerate() {
            // the value is multiplied by negative 1 to make it positive
            let previous_value = if i == 0 { 0.0 } else { -mobility.values[i - 1] };
            let value = -mobility.values[i];
            self.add_plan(*time, move |context| {
                context.update_workplace_mobility(value, previous_value);
            });
        }
    }
    fn update_workplace_mobility(&mut self, value: f64, previous_value: f64) {
        let working_population = self
            .get_data(WorkplaceMobilityDataPlugin)
            .get_working_population();
        println!("Working population: {}", working_population);
        println!("Value: {}, Previous value: {}", value, previous_value);
        match (value, previous_value) {
            // in this case more people will not be working than the previous day, so
            // we we need to sample people and set their mobility to false
            (v, p) if v > p => {
                let decrease = v - p; // the probability someone will not be working
                let people_to_not_work_count =
                    (decrease * working_population as f64).round() as usize;
                let people_to_not_work_sample = self.sample_entities(
                    WorkplaceMobilityRng,
                    with!(Person, WorkplaceMobility(true)),
                    people_to_not_work_count,
                );
                for person in people_to_not_work_sample {
                    self.set_property::<Person, WorkplaceMobility>(
                        person,
                        WorkplaceMobility(false),
                    );
                }
                println!("People not working on day {}: {}", self.get_current_time(), self.query_entity_count(with!(Person, WorkplaceMobility(false))));
            }
            // in this case more people will be working than the previous day, so
            // we need to sample people and set their mobility to true
            (v, p) if v < p => {
                let increase = p - v; // the probability someone will start working
                let people_to_work_count = (increase * working_population as f64).round() as usize;
                let people_to_work_sample = self.sample_entities(
                    WorkplaceMobilityRng,
                    with!(Person, WorkplaceMobility(false)),
                    people_to_work_count,
                );
                for person in people_to_work_sample {
                    self.set_property::<Person, WorkplaceMobility>(person, WorkplaceMobility(true));
                }
                println!("People not working on day {}: {}", self.get_current_time(), self.query_entity_count(with!(Person, WorkplaceMobility(false))));

            }
            (v, p) if v == p => {
                // No change in mobility, do nothing
                println!("People not working on day {}: {}", self.get_current_time(), self.query_entity_count(with!(Person, WorkplaceMobility(false))));

            }
            _ => {
                // Unordered comparisons (NaN), do nothing.
            }
        }
    }
}
impl ContextWorkplaceMobilityExt for Context {}

#[cfg(test)]
mod test {
    use super::*;
    use crate::Age;
    use crate::itinerary_manager::ContextItineraryModifierExt;
    use crate::parameters::{GlobalParams, Params, SettingProperties};
    use crate::pop_reader::parser::{parse_fips_home_id, parse_fips_workplace_id};
    use crate::settings::{Itinerary, Person, SettingCategory, SettingCode};
    use ixa::HashMap;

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

    fn check_workplace_itineraries(
        context: &Context,
        working_expected: Itinerary,
        non_working_expected: Itinerary,
    ) {
        for person in context.query_result_iterator(with!(Person, WorkplaceMobility(true))) {
            let itinerary = context.get_itinerary(person);
            assert_eq!(itinerary, working_expected.itinerary_ratios);
        }
        for person in context.query_result_iterator(with!(Person, WorkplaceMobility(false))) {
            let itinerary = context.get_itinerary(person);
            assert_eq!(itinerary, non_working_expected.itinerary_ratios);
        }
    }

    #[test]
    fn test_update_workplace_mobility() {
        let mut context = setup();
        let workplace_code = SettingCode(parse_fips_workplace_id(b"16037960200003").unwrap().1);
        let home_code = SettingCode(parse_fips_home_id(b"16037960200002").unwrap().1);
        let community_code = home_code.extract_community();
        for i in 0..10 {
            let p = context.add_entity(with!(Person, Age(11))).unwrap();
            if i % 2 == 0 {
                context.set_property::<Person, WorkplaceMobility>(p, WorkplaceMobility(false));
            }
            context.set_property(
                p,
                Itinerary {
                    setting_ids: [
                        Some(home_code),
                        Some(workplace_code),
                        None,
                        Some(community_code),
                    ],
                    itinerary_ratios: [0.3, 0.5, 0.0, 0.2],
                },
            );
        }
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(true))),
            5
        );
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(false))),
            5
        );
        context.update_workplace_mobility(0.2, 0.5);
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(true))),
            8
        );
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(false))),
            2
        );
        context.update_workplace_mobility(0.6, 0.2);
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(true))),
            4
        );
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(false))),
            6
        );
        context.update_workplace_mobility(1.0, 0.6);
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(true))),
            0
        );
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(false))),
            10
        );
        context.update_workplace_mobility(0.0, 1.0);
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(true))),
            10
        );
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(false))),
            0
        );
    }

    #[test]
    fn test_set_workplace_mobility() {
        let mut context = setup();
        let workplace_code = SettingCode(parse_fips_workplace_id(b"16037960200003").unwrap().1);
        let home_code = SettingCode(parse_fips_home_id(b"16037960200002").unwrap().1);
        let community_code = home_code.extract_community();
        let working_itinerary = Itinerary {
            setting_ids: [
                Some(home_code),
                Some(workplace_code),
                None,
                Some(community_code),
            ],
            itinerary_ratios: [0.3, 0.5, 0.0, 0.2],
        };
        let non_working_itinerary = Itinerary {
            setting_ids: [
                Some(home_code),
                Some(workplace_code),
                None,
                Some(community_code),
            ],
            itinerary_ratios: [0.8, 0.0, 0.0, 0.2],
        };
        for _ in 0..10 {
            let p = context.add_entity(with!(Person, Age(11))).unwrap();
            context.set_property::<Person, WorkplaceMobility>(p, WorkplaceMobility(true));
            context.set_property(p, working_itinerary);
        }

        let mobility_data: MobilityData = MobilityData {
            times: vec![0.0, 1.0, 2.0, 3.0],
            dates: vec![
                "2024-06-01".to_owned(),
                "2024-06-02".to_owned(),
                "2024-06-03".to_owned(),
            ],
            values: vec![0.0, -0.4, -0.5, -0.1],
        };
        context.set_workplace_mobility(mobility_data);
        context.add_plan(1.0, move |context| {
            assert_eq!(
                context.query_entity_count(with!(Person, WorkplaceMobility(true))),
                6
            );
            assert_eq!(
                context.query_entity_count(with!(Person, WorkplaceMobility(false))),
                4
            );
            check_workplace_itineraries(context, working_itinerary, non_working_itinerary);
        });
        context.add_plan(2.0, move |context| {
            assert_eq!(
                context.query_entity_count(with!(Person, WorkplaceMobility(true))),
                5
            );
            assert_eq!(
                context.query_entity_count(with!(Person, WorkplaceMobility(false))),
                5
            );
            check_workplace_itineraries(context, working_itinerary, non_working_itinerary);
        });
        context.add_plan(3.0, move |context| {
            assert_eq!(
                context.query_entity_count(with!(Person, WorkplaceMobility(true))),
                9
            );
            assert_eq!(
                context.query_entity_count(with!(Person, WorkplaceMobility(false))),
                1
            );
            check_workplace_itineraries(context, working_itinerary, non_working_itinerary);
        });
        context.execute();
    }
}
