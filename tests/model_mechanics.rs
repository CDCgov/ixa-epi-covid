use std::cell::RefCell;
use std::path::Path;
use std::rc::Rc;

use epimodel::disease::{
    ALL_SETTINGS, Age, Alive, Covid, Person, Setting, SettingCategory, init_settings_and_rates,
    init_transmission_loop,
};
use epimodel::geography::RegionSpec;
use epimodel::interventions::{Intervention, Policy, RedirectTarget, TransmissionPolicy};
use epimodel::isolation::{EligibleForIsolation, TimeBasedIsolationGuidance};
use epimodel::parameters::{GlobalParams, Params, RateFnType, SettingProperties};
use epimodel::pop_reader::parser::{
    parse_fips_home_id, parse_fips_school_id, parse_fips_state_county_id, parse_fips_workplace_id,
};
use epimodel::pop_reader::states::USState;
use epimodel::population::{add_person_to_setting, region_for_fips};
use epimodel::setting_code::SettingCode;
use epimodel::symptoms::{SymptomData, SymptomDelayDistLogNormParams};
use epimodel::{ContextParametersExt, initialize_model};
use ixa::core_epi::prelude::*;
use ixa::{HashMap, assert_almost_eq, prelude::*};
use tempfile::tempdir;

fn base_settings_params() -> Params {
    Params {
        seed: 42,
        max_time: 50.0,
        infectiousness_rate_fn: RateFnType::Constant {
            rate: 0.5,
            duration: 10.0,
        },
        settings_properties: HashMap::from_iter([
            (SettingCategory::Home, SettingProperties { alpha: 0.5 }),
            (SettingCategory::Work, SettingProperties { alpha: 0.5 }),
            (SettingCategory::School, SettingProperties { alpha: 0.5 }),
            (SettingCategory::Community, SettingProperties { alpha: 0.0 }),
        ]),
        itinerary_ratios: HashMap::from_iter([
            (SettingCategory::Home, 0.25),
            (SettingCategory::Work, 0.25),
            (SettingCategory::School, 0.25),
            (SettingCategory::Community, 0.25),
        ]),
        ..Default::default()
    }
}

#[test]
fn end_to_end_input_json_produces_all_reports() {
    let temp_dir = tempdir().unwrap();
    let config_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("input/input.json");

    let mut context = Context::new();
    context.load_global_properties(&config_path).unwrap();
    context
        .report_options()
        .directory(temp_dir.path().to_path_buf())
        .overwrite(true);

    let &Params { seed, max_time, .. } = context.get_params();
    initialize_model(&mut context, seed, max_time, None).unwrap();
    context.execute();
    drop(context);

    for filename in [
        "person_property_count.csv",
        "incidence_report.csv",
        "transmission_report.csv",
        "aggregated_deaths_report.csv",
        "current_hospitalizations_report.csv",
        "attack_rate_report.csv",
        "intervention_report.csv",
    ] {
        let path = temp_dir.path().join(filename);
        assert!(path.exists(), "expected report {filename} to exist");
        assert!(
            std::fs::metadata(&path).unwrap().len() > 0,
            "expected report {filename} to be non-empty"
        );
    }
}

#[test]
fn death_removes_person_from_settings_and_stops_transmission() {
    let mut context = Context::new();
    context.init_random(1);
    let delay = SymptomDelayDistLogNormParams {
        mu: 0.0,
        sigma: 0.0,
    };
    let params = Params {
        probability_mild_given_infect: 1.0,
        infect_to_mild_delay: delay,
        probability_severe_given_mild: HashMap::from_iter([("Age0To120".to_string(), 1.0)]),
        mild_to_severe_delay: delay,
        probability_critical_given_severe: HashMap::from_iter([("Age0To120".to_string(), 1.0)]),
        severe_to_critical_delay: delay,
        probability_dead_given_critical: HashMap::from_iter([("Age0To120".to_string(), 1.0)]),
        critical_to_dead_delay: delay,
        ..base_settings_params()
    };
    context
        .set_global_property_value(GlobalParams, params)
        .unwrap();
    epimodel::parameters::init(&mut context).unwrap();
    init_settings_and_rates(&mut context).unwrap();
    epimodel::symptoms::init(&mut context).unwrap();
    init_transmission_loop(&mut context);

    let home = SettingCode(parse_fips_home_id(b"560010001000001").unwrap().1);
    let work = SettingCode(parse_fips_workplace_id(b"560010001000001").unwrap().1);
    let person = context.add_entity(with!(Person, Age(40))).unwrap();
    let county = region_for_fips(&mut context, home.0);
    context.set_region(person, county);
    add_person_to_setting(&mut context, person, Setting::Home, home);
    add_person_to_setting(&mut context, person, Setting::Work, work);

    context.transmit(None, person, None);
    context.add_plan(10.0, move |ctx| {
        assert!(!ctx.get_property::<Person, Alive>(person).0);
        for setting in ALL_SETTINGS {
            assert!(!ctx.is_setting_member_active(person, setting));
        }
        assert_almost_eq!(
            InfectionManager::<Covid>::intrinsic_infectiousness(ctx, person).unwrap(),
            0.0,
            1e-12
        );
        assert_almost_eq!(
            InfectionManager::<Covid>::susceptibility(ctx, person, None, &None),
            0.0,
            1e-12
        );
    });
    context.execute();
}

#[test]
fn overlapping_workplace_reduction_and_isolation_keep_member_inactive_until_both_end() {
    let mut context = Context::new();
    context.init_random(7);

    let state = RegionSpec::State(USState::WY);
    let mut params = base_settings_params();
    params.policies = HashMap::from_iter([
        (
            "workplace_mobility".to_string(),
            Policy {
                by_setting: Some(SettingCategory::Work),
                redirect: HashMap::from_iter([(
                    SettingCategory::Work,
                    RedirectTarget::AllTo(SettingCategory::Home),
                )]),
                deactivate: true,
                ..Default::default()
            },
        ),
        (
            "isolation_guidance".to_string(),
            Policy {
                redirect: HashMap::from_iter([
                    (
                        SettingCategory::Work,
                        RedirectTarget::AllTo(SettingCategory::Home),
                    ),
                    (
                        SettingCategory::School,
                        RedirectTarget::AllTo(SettingCategory::Home),
                    ),
                    (
                        SettingCategory::Community,
                        RedirectTarget::AllTo(SettingCategory::Home),
                    ),
                ]),
                deactivate: true,
                transmission: Some(TransmissionPolicy {
                    factor: Some(0.1),
                    infectiousness: None,
                    susceptibility: None,
                    settings: vec![SettingCategory::Home],
                }),
                isolation: Some(TimeBasedIsolationGuidance {
                    delay_symptoms_to_isolation: 0.0,
                    minimum_isolation_duration: 2.0,
                    post_symptoms_isolation_duration: 1.0,
                }),
                ..Default::default()
            },
        ),
    ]);
    params.interventions = vec![
        Intervention {
            policy: "workplace_mobility".to_string(),
            region: state,
            acceptance: 1.0,
            start: Some(5.0),
            duration: Some(10.0),
            every: None,
            threshold: None,
        },
        Intervention {
            policy: "isolation_guidance".to_string(),
            region: state,
            acceptance: 1.0,
            start: Some(1.0),
            duration: Some(20.0),
            every: None,
            threshold: None,
        },
    ];
    context
        .set_global_property_value(GlobalParams, params)
        .unwrap();
    epimodel::parameters::init(&mut context).unwrap();
    init_settings_and_rates(&mut context).unwrap();
    epimodel::interventions::init(&mut context).unwrap();

    let home = SettingCode(parse_fips_home_id(b"560010001000001").unwrap().1);
    let work = SettingCode(parse_fips_workplace_id(b"560010001000001").unwrap().1);
    let person = context.add_entity(with!(Person, Age(30))).unwrap();
    let county = region_for_fips(&mut context, home.0);
    context.set_region(person, county);
    add_person_to_setting(&mut context, person, Setting::Home, home);
    add_person_to_setting(&mut context, person, Setting::Work, work);

    context.add_plan(3.0, move |ctx| {
        ctx.set_property(person, EligibleForIsolation(true));
    });
    context.add_plan(3.1, move |ctx| {
        assert!(!ctx.is_setting_member_active(person, Setting::Work));
    });
    context.add_plan(8.0, move |ctx| {
        ctx.set_property(person, EligibleForIsolation(false));
    });
    context.add_plan(8.1, move |ctx| {
        assert!(
            !ctx.is_setting_member_active(person, Setting::Work),
            "should remain inactive while workplace_mobility is active"
        );
    });
    context.add_plan(16.0, move |ctx| {
        assert!(ctx.is_setting_member_active(person, Setting::Work));
    });
    context.execute();
}

#[test]
fn periodic_weekends_redirect_students_without_distorting_non_students() {
    let mut context = Context::new();
    context.init_random(7);

    let mut params = base_settings_params();
    params.policies = HashMap::from_iter([(
        "weekends".to_string(),
        Policy {
            redirect: HashMap::from_iter([(
                SettingCategory::School,
                RedirectTarget::Split(HashMap::from_iter([
                    (SettingCategory::Home, 0.5),
                    (SettingCategory::Community, 0.5),
                ])),
            )]),
            ..Default::default()
        },
    )]);
    params.interventions = vec![Intervention {
        policy: "weekends".to_string(),
        region: RegionSpec::All,
        acceptance: 1.0,
        start: Some(3.0),
        duration: Some(2.0),
        every: Some(7.0),
        threshold: None,
    }];
    context
        .set_global_property_value(GlobalParams, params)
        .unwrap();
    init_settings_and_rates(&mut context).unwrap();
    epimodel::interventions::init(&mut context).unwrap();

    let home = SettingCode(parse_fips_home_id(b"560010001000001").unwrap().1);
    let comm = home.extract_community();
    let school = SettingCode(parse_fips_school_id(b"56001000100001").unwrap().1);
    let work = SettingCode(parse_fips_workplace_id(b"560010001000001").unwrap().1);

    let student = context.add_entity(with!(Person, Age(10))).unwrap();
    add_person_to_setting(&mut context, student, Setting::Home, home);
    add_person_to_setting(&mut context, student, Setting::School, school);
    add_person_to_setting(&mut context, student, Setting::Community, comm);

    let adult = context.add_entity(with!(Person, Age(35))).unwrap();
    add_person_to_setting(&mut context, adult, Setting::Home, home);
    add_person_to_setting(&mut context, adult, Setting::Work, work);
    add_person_to_setting(&mut context, adult, Setting::Community, comm);

    let weekend_days = Rc::new(RefCell::new(0usize));
    let weekday_days = Rc::new(RefCell::new(0usize));

    for day in 0..14 {
        let weekend_days = Rc::clone(&weekend_days);
        let weekday_days = Rc::clone(&weekday_days);
        context.add_plan(day as f64 + 0.5, move |ctx| {
            let student_it = ctx.itinerary::<Setting>(student).unwrap();
            let adult_it = ctx.itinerary::<Setting>(adult).unwrap();
            assert_almost_eq!(adult_it.ratio(Setting::Home), 1.0 / 3.0, 1e-12);
            assert_almost_eq!(adult_it.ratio(Setting::Work), 1.0 / 3.0, 1e-12);
            assert_almost_eq!(adult_it.ratio(Setting::Community), 1.0 / 3.0, 1e-12);

            if student_it.ratio(Setting::School) == 0.0 {
                assert_almost_eq!(student_it.ratio(Setting::Home), 0.5, 1e-12);
                assert_almost_eq!(student_it.ratio(Setting::Community), 0.5, 1e-12);
                *weekend_days.borrow_mut() += 1;
            } else {
                assert_almost_eq!(student_it.ratio(Setting::School), 1.0 / 3.0, 1e-12);
                *weekday_days.borrow_mut() += 1;
            }
        });
    }
    context.execute();

    assert_eq!(*weekend_days.borrow(), 4);
    assert_eq!(*weekday_days.borrow(), 10);
}

#[test]
fn mask_mandate_applies_in_configured_settings_and_clears_on_deactivation() {
    let mut context = Context::new();
    context.init_random(9);

    let county_fips = parse_fips_state_county_id(b"56001").unwrap().1;
    let mut params = base_settings_params();
    params.policies = HashMap::from_iter([(
        "mask_mandate".to_string(),
        Policy {
            transmission: Some(TransmissionPolicy {
                factor: None,
                infectiousness: Some(0.2),
                susceptibility: Some(0.3),
                settings: vec![SettingCategory::Work, SettingCategory::Community],
            }),
            ..Default::default()
        },
    )]);
    params.interventions = vec![Intervention {
        policy: "mask_mandate".to_string(),
        region: RegionSpec::County(county_fips),
        acceptance: 1.0,
        start: Some(5.0),
        duration: Some(10.0),
        every: None,
        threshold: None,
    }];
    context
        .set_global_property_value(GlobalParams, params)
        .unwrap();
    init_settings_and_rates(&mut context).unwrap();
    epimodel::interventions::init(&mut context).unwrap();

    let home = SettingCode(parse_fips_home_id(b"560010001000001").unwrap().1);
    let person = context.add_entity(with!(Person, Age(25))).unwrap();
    let county = region_for_fips(&mut context, home.0);
    context.set_region(person, county);
    add_person_to_setting(&mut context, person, Setting::Home, home);

    context.add_plan(10.0, move |ctx| {
        assert_almost_eq!(
            InfectionManager::<Covid>::setting_infectiousness_modifier(ctx, person, Setting::Work),
            0.2,
            1e-12
        );
        assert_almost_eq!(
            InfectionManager::<Covid>::setting_susceptibility_modifier(
                ctx,
                person,
                Setting::Community,
                &None
            ),
            0.3,
            1e-12
        );
        assert_almost_eq!(
            InfectionManager::<Covid>::setting_infectiousness_modifier(ctx, person, Setting::Home),
            1.0,
            1e-12
        );
    });
    context.add_plan(16.0, move |ctx| {
        assert_almost_eq!(
            InfectionManager::<Covid>::setting_infectiousness_modifier(ctx, person, Setting::Work),
            1.0,
            1e-12
        );
    });
    context.execute();
}

#[test]
fn abort_run_stops_one_day_after_first_death() {
    let mut context = Context::new();
    let params = Params {
        first_death_terminates_run: true,
        ..Default::default()
    };
    context
        .set_global_property_value(GlobalParams, params)
        .unwrap();
    epimodel::abort_run::init(&mut context);

    let person = context.add_entity(with!(Person, Age(70))).unwrap();
    context.add_plan(1.0, move |ctx| {
        ctx.set_property(
            person,
            SymptomData::Dead {
                mild_time: 0.0,
                severe_time: 0.0,
                critical_time: 0.0,
                dead_time: 1.0,
            },
        );
    });
    context.add_plan(5.0, |ctx| {
        ctx.add_entity(with!(Person, Age(20))).unwrap();
    });
    context.execute();

    assert_eq!(context.get_entity_count::<Person>(), 1);
    assert_almost_eq!(context.get_current_time(), 2.0, 1e-12);
}

#[test]
fn negative_time_seeding_delays_transmission_until_t_zero() {
    let mut context = Context::new();
    context.init_random(12);
    context.set_start_time(-1000.0);

    let params = Params {
        initial_prevalence: 0.5,
        infectiousness_rate_fn: RateFnType::Constant {
            rate: 5.0,
            duration: 10.0,
        },
        ..base_settings_params()
    };
    context
        .set_global_property_value(GlobalParams, params)
        .unwrap();
    init_settings_and_rates(&mut context).unwrap();
    init_transmission_loop(&mut context);

    let home = SettingCode(parse_fips_home_id(b"560010001000001").unwrap().1);
    for _ in 0..20 {
        let p = context.add_entity(with!(Person, Age(30))).unwrap();
        add_person_to_setting(&mut context, p, Setting::Home, home);
    }

    let secondary_before_zero = Rc::new(RefCell::new(0usize));
    let secondary_after_zero = Rc::new(RefCell::new(0usize));
    let before_clone = Rc::clone(&secondary_before_zero);
    let after_clone = Rc::clone(&secondary_after_zero);

    context.subscribe_to_event(move |ctx, event: epimodel::disease::TransmissionEvent| {
        if event.infector.is_some() {
            if ctx.get_current_time() < 0.0 {
                *before_clone.borrow_mut() += 1;
            } else {
                *after_clone.borrow_mut() += 1;
            }
        }
    });

    epimodel::importation::init(&mut context).unwrap();
    context.add_plan(20.0, |ctx| ctx.shutdown());
    context.execute();

    assert_eq!(*secondary_before_zero.borrow(), 0);
    assert!(*secondary_after_zero.borrow() > 0);
}
