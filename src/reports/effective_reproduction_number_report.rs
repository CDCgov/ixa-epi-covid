use crate::error::ModelError;
use crate::infectiousness_manager::InfectionData;
use crate::population_loader::{Person, PersonId};
use ixa::profiling::open_span;
use ixa::{ExecutionPhase, HashSet, HashSetExt, prelude::*};
use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, PartialEq, Debug)]
struct EffectiveReproductionNumberReport {
    time: f64,
    effective_reproduction_number: f64,
}

struct EffectiveReproductionNumberContainer {
    infections: usize,
    infectors: HashSet<PersonId>,
}

define_data_plugin!(
    EffectiveReproductionNumberDataPlugin,
    EffectiveReproductionNumberContainer,
    EffectiveReproductionNumberContainer {
        infections: 0,
        infectors: HashSet::new(),
    }
);

define_report!(EffectiveReproductionNumberReport);

fn update_effective_reproduction_number(context: &mut Context, infector: Option<PersonId>) {
    let data = context.get_data_mut(EffectiveReproductionNumberDataPlugin);
    if let Some(infector) = infector {
        data.infectors.insert(infector);
        data.infections += 1;
    }
}

fn record_effective_reproduction_number(context: &mut Context) {
    let data = context.get_data_mut(EffectiveReproductionNumberDataPlugin);
    let effective_reproduction_number = if data.infectors.is_empty() {
        0.0
    } else {
        data.infections as f64 / data.infectors.len() as f64
    };
    data.infections = 0;
    data.infectors.clear();

    context.send_report(EffectiveReproductionNumberReport {
        time: context.get_current_time(),
        effective_reproduction_number,
    });
}

/// # Errors
///
/// Will return `ModelError` if the report cannot be added
pub fn init(context: &mut Context, file_name: &str, period: f64) -> Result<(), ModelError> {
    context.add_report::<EffectiveReproductionNumberReport>(file_name)?;
    context.subscribe_to_event::<PropertyChangeEvent<Person, InfectionData>>(|context, event| {
        let _span = open_span("effective_reproduction_number_report");
        if let InfectionData::Infectious { infected_by, .. } = event.current {
            update_effective_reproduction_number(context, infected_by);
        }
    });

    context.add_periodic_plan_with_phase(
        period,
        move |context: &mut Context| {
            record_effective_reproduction_number(context);
        },
        ExecutionPhase::Last,
    );
    Ok(())
}

#[cfg(test)]
mod test {
    use crate::population_loader::Person;
    use crate::{
        Age,
        infectiousness_manager::InfectionContextExt,
        parameters::{ContextParametersExt, GlobalParams, Params},
        population_loader::PersonId,
        rate_fns::load_rate_fns,
        reports::ReportParams,
        settings::SettingCode,
    };
    use ixa::{
        Context, ContextEntitiesExt, ContextGlobalPropertiesExt, ContextRandomExt,
        ContextReportExt, csv, with,
    };
    use std::path::PathBuf;
    use tempfile::tempdir;

    fn setup_context_with_report(effective_reproduction_number_report: ReportParams) -> Context {
        let mut context = Context::new();
        context
            .set_global_property_value(
                GlobalParams,
                Params {
                    max_time: 10.0,
                    effective_reproduction_number_report,
                    ..Default::default()
                },
            )
            .unwrap();
        context.init_random(context.get_params().seed);
        load_rate_fns(&mut context).unwrap();
        context
    }

    #[test]
    fn test_generate_effective_reproduction_number_report() {
        let mut context = setup_context_with_report(ReportParams {
            write: true,
            filename: Some("output.csv".to_string()),
            period: Some(2.0),
        });

        let temp_dir = tempdir().unwrap();
        let path = PathBuf::from(&temp_dir.path());
        let config = context.report_options();
        config.directory(path.clone());

        let source: PersonId = context.add_entity(with!(Person, Age(30))).unwrap();
        let target1: PersonId = context.add_entity(with!(Person, Age(30))).unwrap();
        let target2: PersonId = context.add_entity(with!(Person, Age(30))).unwrap();
        let target3: PersonId = context.add_entity(with!(Person, Age(30))).unwrap();
        let target4: PersonId = context.add_entity(with!(Person, Age(30))).unwrap();
        let home: SettingCode = SettingCode::arbitrary_home_code();
        let setting = Some(home);

        context.infect_person(source, None, None);
        crate::reports::init(&mut context).unwrap();

        context.add_plan(1.5, move |context| {
            context.infect_person(target1, Some(source), setting);
            context.infect_person(target2, Some(source), setting);
        });
        context.add_plan(3.1, move |context| {
            context.infect_person(target3, Some(source), setting);
        });
        context.add_plan(5.0, move |context| {
            context.infect_person(target4, Some(source), setting);
        });
        context.add_plan(6.0, move |context| {
            context.shutdown();
        });
        context.execute();

        let Params {
            effective_reproduction_number_report,
            ..
        } = context.get_params().clone();
        let file_path = if let Some(name) = effective_reproduction_number_report.filename {
            path.join(name)
        } else {
            panic!("No report name specified");
        };

        assert!(file_path.exists());
        std::mem::drop(context);

        assert!(file_path.exists());
        let mut reader = csv::Reader::from_path(file_path).unwrap();
        let mut line_count = 0;
        for result in reader.deserialize() {
            let record: crate::reports::effective_reproduction_number_report::EffectiveReproductionNumberReport = result.unwrap();
            match record.time {
                0.0 => assert_eq!(record.effective_reproduction_number, 0.0),
                2.0 => assert_eq!(record.effective_reproduction_number, 2.0),
                4.0 => assert_eq!(record.effective_reproduction_number, 1.0),
                6.0 => assert_eq!(record.effective_reproduction_number, 1.0),
                _ => panic!("Unexpected time value: {}", record.time),
            }
            line_count += 1;
        }
        assert_eq!(line_count, 4);
    }
}
