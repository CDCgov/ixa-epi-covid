use crate::error::ModelError;
use crate::{
    parameters::{ContextParametersExt, Params},
    population_loader::Person,
    symptom_status_manager::SymptomStatus,
};
use ixa::{ExecutionPhase, prelude::*};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Debug, Clone, Copy)]
pub struct DeathsStoppingCriteria {
    pub time: f64,
    pub count: u32,
}

impl DeathsStoppingCriteria {
    pub fn validate(&self) -> Result<(), ModelError> {
        if !self.time.is_finite() || self.time < 0.0 {
            return Err(ModelError::ModelError(
                "Time must be finite and non-negative".to_string(),
            ));
        }
        if self.count == 0 {
            return Err(ModelError::ModelError(
                "Count must be greater than zero".to_string(),
            ));
        }
        Ok(())
    }
}

pub fn init(context: &mut Context) {
    let Params {
        first_death_terminates_run,
        deaths_stopping_criteria,
        ..
    } = context.get_params().clone();
    if first_death_terminates_run {
        context.subscribe_to_event::<PropertyChangeEvent<Person, SymptomStatus>>(
            move |context, event| {
                if event.current == SymptomStatus::Dead {
                    context.add_plan(context.get_current_time() + 1.0, move |context| {
                        context.shutdown();
                    });
                }
            },
        );
    }
    for criteria in deaths_stopping_criteria {
        context.add_plan_with_phase(
            criteria.time,
            move |context| {
                let death_count =
                    context.query_entity_count(with!(Person, SymptomStatus::Dead)) as u32;
                if death_count >= criteria.count {
                    context.shutdown();
                }
            },
            ExecutionPhase::Last,
        );
    }
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::parameters::GlobalParams;
    use crate::{population_loader::Age, symptom_status_manager::SymptomData};
    use ixa::assert_almost_eq;

    fn setup(first_death_terminates_run: bool) -> Context {
        let mut context = Context::new();
        let parameters = Params {
            first_death_terminates_run,
            ..Default::default()
        };
        context
            .set_global_property_value(GlobalParams, parameters)
            .unwrap();
        init(&mut context);
        context
    }

    fn setup_with_stopping_criteria(
        deaths_stopping_criteria: Vec<DeathsStoppingCriteria>,
    ) -> Context {
        let mut context = Context::new();
        let parameters = Params {
            deaths_stopping_criteria,
            ..Default::default()
        };
        context
            .set_global_property_value(GlobalParams, parameters)
            .unwrap();
        init(&mut context);
        context
    }

    #[test]
    fn test_abort_run() {
        let mut context = setup(true);
        let person1 = context.add_entity(with!(Person, Age(21))).unwrap();
        let _ = context.add_entity(with!(Person, Age(22))).unwrap();
        context.add_plan(1.0, move |context| {
            context.set_property::<Person, SymptomData>(
                person1,
                SymptomData::Dead {
                    mild_time: 0.0,
                    severe_time: 0.0,
                    critical_time: 0.0,
                    dead_time: 1.0,
                },
            );
        });
        context.add_plan(3.0, move |context| {
            let _ = context.add_entity(with!(Person, Age(23))).unwrap();
        });
        context.execute();
        assert_eq!(context.get_entity_count::<Person>(), 2);
        assert_almost_eq!(context.get_current_time(), 2.0, 0.0);
    }

    #[test]
    fn test_continue_run() {
        let mut context = setup(false);
        let person1 = context.add_entity(with!(Person, Age(21))).unwrap();
        let _ = context.add_entity(with!(Person, Age(22))).unwrap();
        context.add_plan(1.0, move |context| {
            context.set_property::<Person, SymptomData>(
                person1,
                SymptomData::Dead {
                    mild_time: 0.0,
                    severe_time: 0.0,
                    critical_time: 0.0,
                    dead_time: 1.0,
                },
            );
        });
        context.add_plan(3.0, move |context| {
            let _ = context.add_entity(with!(Person, Age(23))).unwrap();
        });
        context.execute();
        assert_eq!(context.get_entity_count::<Person>(), 3);
        assert_almost_eq!(context.get_current_time(), 3.0, 0.0);
    }

    #[test]
    fn test_deaths_stopping_criteria_validate() {
        assert!(
            DeathsStoppingCriteria {
                time: 0.0,
                count: 1
            }
            .validate()
            .is_ok()
        );
        assert!(
            DeathsStoppingCriteria {
                time: 2.0,
                count: 3
            }
            .validate()
            .is_ok()
        );
        assert!(
            DeathsStoppingCriteria {
                time: -1.0,
                count: 1
            }
            .validate()
            .is_err()
        );
        assert!(
            DeathsStoppingCriteria {
                time: 1.0,
                count: 0
            }
            .validate()
            .is_err()
        );
        assert!(
            DeathsStoppingCriteria {
                time: -1.0,
                count: 0
            }
            .validate()
            .is_err()
        );
    }

    #[test]
    fn test_single_stopping_criteria() {
        let deaths_stopping_criteria = vec![DeathsStoppingCriteria {
            time: 1.0,
            count: 1,
        }];
        let mut context = setup_with_stopping_criteria(deaths_stopping_criteria);
        let person1 = context.add_entity(with!(Person, Age(21))).unwrap();
        let _ = context.add_entity(with!(Person, Age(22))).unwrap();
        context.add_plan(0.5, move |context| {
            context.set_property::<Person, SymptomData>(
                person1,
                SymptomData::Dead {
                    mild_time: 0.0,
                    severe_time: 0.0,
                    critical_time: 0.0,
                    dead_time: 0.5,
                },
            );
        });
        context.add_plan(3.0, move |context| {
            let _ = context.add_entity(with!(Person, Age(23))).unwrap();
        });
        context.execute();
        assert_eq!(context.get_entity_count::<Person>(), 2);
        assert_almost_eq!(context.get_current_time(), 1.0, 0.0);
    }

    #[test]
    fn test_multiple_stopping_criteria() {
        let deaths_stopping_criteria = vec![
            DeathsStoppingCriteria {
                time: 1.0,
                count: 1,
            },
            DeathsStoppingCriteria {
                time: 2.0,
                count: 2,
            },
            DeathsStoppingCriteria {
                time: 3.0,
                count: 3,
            },
            DeathsStoppingCriteria {
                time: 4.0,
                count: 4,
            },
        ];
        let mut context = setup_with_stopping_criteria(deaths_stopping_criteria);
        let person1 = context.add_entity(with!(Person, Age(21))).unwrap();
        let person2 = context.add_entity(with!(Person, Age(21))).unwrap();
        let person3 = context.add_entity(with!(Person, Age(21))).unwrap();
        let person4 = context.add_entity(with!(Person, Age(21))).unwrap();
        let vec = vec![person1, person2, person3, person4];
        context.add_plan(3.5, move |context| {
            for person in vec {
                context.set_property::<Person, SymptomData>(
                    person,
                    SymptomData::Dead {
                        mild_time: 0.0,
                        severe_time: 0.0,
                        critical_time: 0.0,
                        dead_time: 3.5,
                    },
                );
            }
        });
        context.add_plan(5.0, move |context| {
            let _ = context.add_entity(with!(Person, Age(23))).unwrap();
        });
        context.execute();
        assert_eq!(context.get_entity_count::<Person>(), 4);
        assert_almost_eq!(context.get_current_time(), 4.0, 0.0);
    }

    #[test]
    fn test_execution_phase_stopping_criteria() {
        let deaths_stopping_criteria = vec![DeathsStoppingCriteria {
            time: 1.0,
            count: 1,
        }];
        let mut context = setup_with_stopping_criteria(deaths_stopping_criteria);
        let person1 = context.add_entity(with!(Person, Age(21))).unwrap();
        context.add_plan(1.0, move |context| {
            context.set_property::<Person, SymptomData>(
                person1,
                SymptomData::Dead {
                    mild_time: 0.0,
                    severe_time: 0.0,
                    critical_time: 0.0,
                    dead_time: 1.0,
                },
            );
        });
        context.add_plan(5.0, move |context| {
            let _ = context.add_entity(with!(Person, Age(23))).unwrap();
        });
        context.execute();
        assert_eq!(context.get_entity_count::<Person>(), 1);
        assert_almost_eq!(context.get_current_time(), 1.0, 0.0);
    }
}
