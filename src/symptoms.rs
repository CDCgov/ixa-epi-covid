use ixa::core_epi::prelude::*;
use ixa::prelude::*;
use ixa::{EqHash, define_derived_property, define_rng, impl_property};
use rand_distr::LogNormal;
use serde::{Deserialize, Serialize};

use crate::disease::{ALL_SETTINGS, Age, Alive, Deceased, InfectionStatus, Person, PersonId};
use crate::error::ModelError;
use crate::parameters::{ContextParametersExt, SymptomAgeGroupsParam};

define_rng!(SymptomsRng);

#[derive(Serialize, Deserialize, Debug, Copy, Clone, EqHash)]
pub enum SymptomData {
    NoSymptoms,
    Mild {
        mild_time: f64,
    },
    Severe {
        mild_time: f64,
        severe_time: f64,
    },
    Critical {
        mild_time: f64,
        severe_time: f64,
        critical_time: f64,
    },
    Resolved {
        mild_time: f64,
        severe_time: Option<f64>,
        critical_time: Option<f64>,
        resolved_time: f64,
    },
    Dead {
        mild_time: f64,
        severe_time: f64,
        critical_time: f64,
        dead_time: f64,
    },
}

impl_property!(SymptomData, Person, default_const = SymptomData::NoSymptoms);

define_derived_property!(
    enum SymptomStatus {
        NoSymptoms,
        Mild,
        Severe,
        Critical,
        Resolved,
        Dead,
    },
    Person,
    [SymptomData],
    [],
    |symptom_data| match symptom_data {
        SymptomData::NoSymptoms => SymptomStatus::NoSymptoms,
        SymptomData::Mild { .. } => SymptomStatus::Mild,
        SymptomData::Severe { .. } => SymptomStatus::Severe,
        SymptomData::Critical { .. } => SymptomStatus::Critical,
        SymptomData::Resolved { .. } => SymptomStatus::Resolved,
        SymptomData::Dead { .. } => SymptomStatus::Dead,
    }
);

define_derived_property!(
    struct PresenceOfSymptoms(bool),
    Person,
    [SymptomData],
    [],
    |symptom_data| match symptom_data {
        SymptomData::Mild { .. } | SymptomData::Severe { .. } | SymptomData::Critical { .. } => {
            PresenceOfSymptoms(true)
        }
        SymptomData::NoSymptoms | SymptomData::Resolved { .. } | SymptomData::Dead { .. } => {
            PresenceOfSymptoms(false)
        }
    }
);

define_derived_property!(
    enum HospitalizationStatus {
        NotHospitalized,
        Hospitalized,
    },
    Person,
    [SymptomData],
    [],
    |symptom_data| match symptom_data {
        SymptomData::Severe { .. } | SymptomData::Critical { .. } => {
            HospitalizationStatus::Hospitalized
        }
        _ => HospitalizationStatus::NotHospitalized,
    }
);

define_derived_property!(
    struct SymptomAgeGroupIndex(usize),
    Person,
    [Age],
    [SymptomAgeGroupsParam],
    |age, ordered_age_groups| {
        for (index, group) in ordered_age_groups.iter().enumerate() {
            if age.0 >= group.min && age.0 <= group.max {
                return SymptomAgeGroupIndex(index);
            }
        }
        panic!("No valid age group for age {}", age.0);
    }
);

#[derive(Debug, Serialize, Deserialize, Copy, Clone)]
pub struct SymptomDelayDistLogNormParams {
    pub mu: f64,
    pub sigma: f64,
}

impl SymptomDelayDistLogNormParams {
    pub fn validate(&self, param_name: &str) -> Result<(), ModelError> {
        if self.sigma < 0.0 {
            Err(ModelError::ModelError(format!(
                "sigma value for {param_name} is {}; log normal distribution sigmas must be non-negative.",
                self.sigma
            )))
        } else {
            Ok(())
        }
    }

    fn to_dist(self) -> LogNormal<f64> {
        LogNormal::new(self.mu, self.sigma).unwrap()
    }
}

/// Precomputed age-indexed probabilities and delay distributions so transitions avoid
/// cloning `Params` or hashing age group labels.
struct SymptomConfig {
    probs_by_age_group: Vec<[f64; 3]>,
    mild_to_severe: LogNormal<f64>,
    mild_to_resolved: LogNormal<f64>,
    severe_to_critical: LogNormal<f64>,
    severe_to_resolved: LogNormal<f64>,
    critical_to_dead: LogNormal<f64>,
    critical_to_resolved: LogNormal<f64>,
}

impl Default for SymptomConfig {
    fn default() -> Self {
        let zero = LogNormal::new(0.0, 0.0).unwrap();
        Self {
            probs_by_age_group: Vec::new(),
            mild_to_severe: zero,
            mild_to_resolved: zero,
            severe_to_critical: zero,
            severe_to_resolved: zero,
            critical_to_dead: zero,
            critical_to_resolved: zero,
        }
    }
}

define_data_plugin!(SymptomConfigPlugin, SymptomConfig, SymptomConfig::default());

fn draw_transition_time(context: &Context, dist: LogNormal<f64>) -> f64 {
    context.get_current_time() + context.sample_distr(SymptomsRng, dist)
}

fn handle_death(context: &mut Context, person: PersonId) {
    context.set_property(person, Alive(false));
    context.set_modifier(
        person,
        Deceased,
        TransmissionModifier::new().infectiousness(0.0),
    );
    for setting in ALL_SETTINGS {
        context.deactivate_setting_member(person, setting);
    }
}

fn process_symptom_change(context: &mut Context, event: PropertyChangeEvent<Person, SymptomData>) {
    let person = event.entity_id;

    match event.current {
        SymptomData::Dead { .. } => {
            handle_death(context, person);
            return;
        }
        SymptomData::NoSymptoms | SymptomData::Resolved { .. } => return,
        _ => {}
    }

    let age_group_index = context
        .get_property::<Person, SymptomAgeGroupIndex>(person)
        .0;
    let config = context.get_data(SymptomConfigPlugin);
    let [p_severe, p_critical, p_dead] = config.probs_by_age_group[age_group_index];

    match event.current {
        SymptomData::Mild { mild_time } => {
            if context.sample_bool(SymptomsRng, p_severe) {
                let severe_time = draw_transition_time(context, config.mild_to_severe);
                context.add_plan(severe_time, move |ctx| {
                    ctx.set_property(
                        person,
                        SymptomData::Severe {
                            mild_time,
                            severe_time,
                        },
                    );
                });
            } else {
                let resolved_time = draw_transition_time(context, config.mild_to_resolved);
                context.add_plan(resolved_time, move |ctx| {
                    ctx.set_property(
                        person,
                        SymptomData::Resolved {
                            mild_time,
                            severe_time: None,
                            critical_time: None,
                            resolved_time,
                        },
                    );
                });
            }
        }
        SymptomData::Severe {
            mild_time,
            severe_time,
        } => {
            if context.sample_bool(SymptomsRng, p_critical) {
                let critical_time = draw_transition_time(context, config.severe_to_critical);
                context.add_plan(critical_time, move |ctx| {
                    ctx.set_property(
                        person,
                        SymptomData::Critical {
                            mild_time,
                            severe_time,
                            critical_time,
                        },
                    );
                });
            } else {
                let resolved_time = draw_transition_time(context, config.severe_to_resolved);
                context.add_plan(resolved_time, move |ctx| {
                    ctx.set_property(
                        person,
                        SymptomData::Resolved {
                            mild_time,
                            severe_time: Some(severe_time),
                            critical_time: None,
                            resolved_time,
                        },
                    );
                });
            }
        }
        SymptomData::Critical {
            mild_time,
            severe_time,
            critical_time,
        } => {
            if context.sample_bool(SymptomsRng, p_dead) {
                let dead_time = draw_transition_time(context, config.critical_to_dead);
                context.add_plan(dead_time, move |ctx| {
                    ctx.set_property(
                        person,
                        SymptomData::Dead {
                            mild_time,
                            severe_time,
                            critical_time,
                            dead_time,
                        },
                    );
                });
            } else {
                let resolved_time = draw_transition_time(context, config.critical_to_resolved);
                context.add_plan(resolved_time, move |ctx| {
                    ctx.set_property(
                        person,
                        SymptomData::Resolved {
                            mild_time,
                            severe_time: Some(severe_time),
                            critical_time: Some(critical_time),
                            resolved_time,
                        },
                    );
                });
            }
        }
        SymptomData::NoSymptoms | SymptomData::Resolved { .. } | SymptomData::Dead { .. } => {}
    }
}

pub fn init(context: &mut Context) -> Result<(), IxaError> {
    let ordered_age_groups = context
        .get_global_property_value(SymptomAgeGroupsParam)
        .expect("Expected SymptomAgeGroupsParam to be set")
        .clone();

    let (probability_mild_given_infect, infect_to_mild_dist, symptom_config) = {
        let params = context.get_params();
        let probs_by_age_group = ordered_age_groups
            .iter()
            .map(|group| {
                [
                    params.probability_severe_given_mild[&group.label],
                    params.probability_critical_given_severe[&group.label],
                    params.probability_dead_given_critical[&group.label],
                ]
            })
            .collect();
        let config = SymptomConfig {
            probs_by_age_group,
            mild_to_severe: params.mild_to_severe_delay.to_dist(),
            mild_to_resolved: params.mild_to_resolved_delay.to_dist(),
            severe_to_critical: params.severe_to_critical_delay.to_dist(),
            severe_to_resolved: params.severe_to_resolved_delay.to_dist(),
            critical_to_dead: params.critical_to_dead_delay.to_dist(),
            critical_to_resolved: params.critical_to_resolved_delay.to_dist(),
        };
        (
            params.probability_mild_given_infect,
            params.infect_to_mild_delay.to_dist(),
            config,
        )
    };

    *context.get_data_mut(SymptomConfigPlugin) = symptom_config;

    context.subscribe_to_event(
        move |context, event: PropertyChangeEvent<Person, InfectionStatus>| {
            if event.current == InfectionStatus::Infectious
                && context.sample_bool(SymptomsRng, probability_mild_given_infect)
            {
                let mild_time = draw_transition_time(context, infect_to_mild_dist);
                let person = event.entity_id;
                context.add_plan(mild_time, move |ctx| {
                    ctx.set_property(person, SymptomData::Mild { mild_time });
                });
            }
        },
    );

    context.subscribe_to_event(
        move |context, event: PropertyChangeEvent<Person, SymptomData>| {
            process_symptom_change(context, event);
        },
    );

    Ok(())
}
