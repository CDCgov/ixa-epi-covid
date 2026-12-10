use ixa::{calendar::Date, impl_derived_property, prelude::*};
use serde::Serialize;

use crate::{
    Params,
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
    mobility: Vec<(Date, f64)>,
}

impl WorkplaceMobilityData {
    pub fn new() -> Self {
        Self {
            working_population: 0,
            mobility: Vec::new(),
        }
    }

    pub fn set_working_population(&mut self, working_population: u32) {
        self.working_population = working_population;
    }

    pub fn get_working_population(&self) -> u32 {
        self.working_population
    }

    pub fn store_mobility_data(&mut self, mobility: MobilityData) {
        self.mobility = mobility.dates.into_iter().zip(mobility.values).collect();
    }
    pub fn next_data(&mut self) -> Option<(Date, f64)> {
        if self.mobility.is_empty() {
            None
        } else {
            Some(self.mobility.remove(0))
        }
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
    fn set_workplace_mobility_modifier(&mut self, mobility: MobilityData) {
        self.get_data_mut(WorkplaceMobilityDataPlugin)
            .store_mobility_data(mobility);

        let mut activity_matrix = [[0.0; SETTING_COUNT]; SETTING_COUNT];
        activity_matrix[SettingCategory::Work][SettingCategory::Home] = 1.0;
        let itinerary_transition_matrix =
            create_itinerary_transition_matrix(Some(activity_matrix), None, None);
        self.setup_itinerary_modifier(
            WorkplaceMobility(false),
            itinerary_transition_matrix,
            SettingMembershipMethod::EventDriven,
        );

        self.schedule_next_mobility_modifier(0.0);
    }

    fn schedule_next_mobility_modifier(&mut self, previous_value: f64) {
        let Params { start_date, .. } = self.get_params().clone();
        let next = self.get_data_mut(WorkplaceMobilityDataPlugin).next_data();

        let Some((date, value)) = next else {
            return;
        };

        self.add_plan(start_date.days_until(date) as f64, move |context| {
            context.update_workplace_mobility_modifier(value, previous_value);
            context.schedule_next_mobility_modifier(value);
        });
    }

    fn update_workplace_mobility_modifier(&mut self, value: f64, previous_value: f64) {
        let working_population = self
            .get_data(WorkplaceMobilityDataPlugin)
            .get_working_population();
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
            }
            _ => {
                // v == p or Unordered comparisons (NaN), do nothing. Unordered comparisons should not occur due to prior validation.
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
    use crate::settings::{Itinerary, Person, SettingCategory, SettingCode, is_an_active_member};
    use ixa::{ExecutionPhase, HashMap};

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

    fn check_setting_membership(context: &mut Context, workplace_code: SettingCode) {
        for person in context
            .query_result_iterator(with!(Person, WorkplaceMobility(true)))
            .collect::<Vec<EntityId<Person>>>()
        {
            assert!(is_an_active_member(context, person, workplace_code));
        }
        for person in context
            .query_result_iterator(with!(Person, WorkplaceMobility(false)))
            .collect::<Vec<EntityId<Person>>>()
        {
            assert!(!is_an_active_member(context, person, workplace_code));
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
        context.update_workplace_mobility_modifier(0.2, 0.5);
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(true))),
            8
        );
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(false))),
            2
        );
        context.update_workplace_mobility_modifier(0.6, 0.2);
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(true))),
            4
        );
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(false))),
            6
        );
        context.update_workplace_mobility_modifier(1.0, 0.6);
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(true))),
            0
        );
        assert_eq!(
            context.query_entity_count(with!(Person, WorkplaceMobility(false))),
            10
        );
        context.update_workplace_mobility_modifier(0.0, 1.0);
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
            dates: vec![
                Date::new(2020, 1, 1).unwrap(),
                Date::new(2020, 1, 2).unwrap(),
                Date::new(2020, 1, 3).unwrap(),
                Date::new(2020, 1, 4).unwrap(),
            ],
            values: vec![0.0, 0.4, 0.5, 0.1],
        };
        context.set_workplace_mobility_modifier(mobility_data);
        context.add_plan_with_phase(
            1.0,
            move |context| {
                assert_eq!(
                    context.query_entity_count(with!(Person, WorkplaceMobility(true))),
                    6
                );
                assert_eq!(
                    context.query_entity_count(with!(Person, WorkplaceMobility(false))),
                    4
                );
                check_workplace_itineraries(context, working_itinerary, non_working_itinerary);
                check_setting_membership(context, workplace_code);
            },
            ExecutionPhase::Last,
        );
        context.add_plan_with_phase(
            2.0,
            move |context| {
                assert_eq!(
                    context.query_entity_count(with!(Person, WorkplaceMobility(true))),
                    5
                );
                assert_eq!(
                    context.query_entity_count(with!(Person, WorkplaceMobility(false))),
                    5
                );
                check_workplace_itineraries(context, working_itinerary, non_working_itinerary);
                check_setting_membership(context, workplace_code);
            },
            ExecutionPhase::Last,
        );
        context.add_plan_with_phase(
            3.0,
            move |context| {
                assert_eq!(
                    context.query_entity_count(with!(Person, WorkplaceMobility(true))),
                    9
                );
                assert_eq!(
                    context.query_entity_count(with!(Person, WorkplaceMobility(false))),
                    1
                );
                check_workplace_itineraries(context, working_itinerary, non_working_itinerary);
                check_setting_membership(context, workplace_code);
            },
            ExecutionPhase::Last,
        );
        context.execute();
    }
}
