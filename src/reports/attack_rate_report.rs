use ixa::{ExecutionPhase, prelude::*};
use serde::{Deserialize, Serialize};

use crate::disease::{Age, InfectionStatus, Person};
use crate::error::ModelError;
use crate::parameters::AttackRateAgeGroupsParam;

define_derived_property!(
    struct AttackRateAgeGroupIndex(usize),
    Person,
    [Age],
    [AttackRateAgeGroupsParam],
    |age, ordered_age_groups| {
        for (index, group) in ordered_age_groups.iter().enumerate() {
            if age.0 >= group.min && age.0 <= group.max {
                return AttackRateAgeGroupIndex(index);
            }
        }
        panic!("No valid age group for age {}", age.0);
    }
);

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct AttackRateReport {
    t_upper: f64,
    age_group: String,
    attack_rate: f64,
}

define_report!(AttackRateReport);

struct AttackRateReportData {
    infected: Vec<usize>,
    population: Vec<usize>,
}

define_data_plugin!(
    AttackRateReportDataPlugin,
    AttackRateReportData,
    |context| {
        let num_age_groups = context
            .get_global_property_value(AttackRateAgeGroupsParam)
            .expect("Expected AttackRateAgeGroupsParam to be set")
            .len();
        AttackRateReportData {
            infected: vec![0; num_age_groups],
            population: vec![0; num_age_groups],
        }
    }
);

pub fn init(context: &mut Context, file_name: &str, period: f64) -> Result<(), ModelError> {
    context.add_report::<AttackRateReport>(file_name)?;

    if let Some(age_groups) = context
        .get_global_property_value(AttackRateAgeGroupsParam)
        .cloned()
    {
        let mut population = vec![0; age_groups.len()];
        for (index, _) in age_groups.iter().enumerate() {
            population[index] =
                context.query_entity_count(with!(Person, AttackRateAgeGroupIndex(index)));
        }
        context.get_data_mut(AttackRateReportDataPlugin).population = population;
    }

    context.subscribe_to_event::<PropertyChangeEvent<Person, InfectionStatus>>(|context, event| {
        if event.current == InfectionStatus::Infectious {
            let group_index = context
                .get_property::<Person, AttackRateAgeGroupIndex>(event.entity_id)
                .0;
            context.get_data_mut(AttackRateReportDataPlugin).infected[group_index] += 1;
        }
    });

    context.add_periodic_plan_with_phase(
        period,
        move |context: &mut Context| {
            let data = context.get_data(AttackRateReportDataPlugin);
            let age_groups = context
                .get_global_property_value(AttackRateAgeGroupsParam)
                .expect("Expected AttackRateAgeGroupsParam to be set");
            for (index, age_group) in age_groups.iter().enumerate() {
                context.send_report(AttackRateReport {
                    t_upper: context.get_current_time(),
                    age_group: age_group.label.clone(),
                    attack_rate: data.infected[index] as f64 / data.population[index] as f64,
                });
            }
        },
        ExecutionPhase::Last,
    );

    Ok(())
}
