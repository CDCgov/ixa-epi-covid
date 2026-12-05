use std::path::PathBuf;

use ixa::HashMap;
use ixa::core_epi::prelude::*;
use ixa::prelude::*;
use ixa::profiling::open_span;

use crate::disease::{Age, Person, PersonId, Region, Setting, register_setting_code};
use crate::error::ModelError;
use crate::parameters::ContextParametersExt;
use crate::pop_reader::{
    FIPSCode, PersonRecord,
    archive::{PersonRecordIterator, set_data_path},
};
use crate::setting_code::SettingCode;

/// Looks up or creates the `Region::County` (and parent `Region::State`) for a FIPS code.
pub fn region_for_fips(context: &mut Context, fips: FIPSCode) -> RegionId {
    let state = context.region_for_key(Region::State, None, fips.state_code());
    context.region_for_key(Region::County, Some(state), fips.county_code())
}

/// Adds `person` to the setting group identified by `code`, registering its region and code.
pub fn add_person_to_setting(
    context: &mut Context,
    person: PersonId,
    setting: Setting,
    code: SettingCode,
) -> SettingGroupId<Setting> {
    let group = context.setting_group_for_key(setting, code);
    if context.setting_group_region(group).is_none() {
        let county = region_for_fips(context, code.0);
        context.set_setting_group_region(group, county);
        register_setting_code(context, group, code);
    }
    context.add_setting_member(group, person);
    group
}

/// Local cache of FIPS state/county codes to `RegionId` during bulk population loading.
#[derive(Default)]
struct RegionCache {
    states: HashMap<u8, RegionId>,
    counties: HashMap<(u8, u16), RegionId>,
}

impl RegionCache {
    fn county_for(&mut self, context: &mut Context, fips: FIPSCode) -> RegionId {
        let state_code = fips.state_code();
        let county_code = fips.county_code();
        if let Some(&county) = self.counties.get(&(state_code, county_code)) {
            return county;
        }
        let state = *self
            .states
            .entry(state_code)
            .or_insert_with(|| context.region_for_key(Region::State, None, state_code));
        let county = context.region_for_key(Region::County, Some(state), county_code);
        self.counties.insert((state_code, county_code), county);
        county
    }
}

fn add_person_to_setting_cached(
    context: &mut Context,
    regions: &mut RegionCache,
    person: PersonId,
    setting: Setting,
    code: SettingCode,
    track_setting_codes: bool,
) {
    let county = regions.county_for(context, code.0);
    let group = context.setting_group_for_key_in_region(setting, code, county);
    if track_setting_codes {
        register_setting_code(context, group, code);
    }
    context.add_setting_member(group, person);
}

fn create_person_from_record(
    context: &mut Context,
    regions: &mut RegionCache,
    record: PersonRecord,
    track_setting_codes: bool,
) -> Result<PersonId, ModelError> {
    let home_fips = record.home_id.ok_or_else(|| {
        ModelError::ModelError("person record is missing required home_id".to_string())
    })?;
    let home_code = SettingCode(home_fips);
    let community_code = home_code.extract_community();

    let person = context.add_entity(with!(Person, Age(record.age)))?;
    let home_county = regions.county_for(context, home_fips);
    context.set_region(person, home_county);

    add_person_to_setting_cached(
        context,
        regions,
        person,
        Setting::Home,
        home_code,
        track_setting_codes,
    );
    add_person_to_setting_cached(
        context,
        regions,
        person,
        Setting::Community,
        community_code,
        track_setting_codes,
    );

    if let Some(work_fips) = record.work_id {
        add_person_to_setting_cached(
            context,
            regions,
            person,
            Setting::Work,
            SettingCode(work_fips),
            track_setting_codes,
        );
    }
    if let Some(school_fips) = record.school_id {
        add_person_to_setting_cached(
            context,
            regions,
            person,
            Setting::School,
            SettingCode(school_fips),
            track_setting_codes,
        );
    }

    Ok(person)
}

pub fn init(
    context: &mut Context,
    synth_population_override: Option<PathBuf>,
) -> Result<(), ModelError> {
    let _span = open_span("load_synth_population");
    let (file, track_setting_codes) = {
        let params = context.get_params();
        let file =
            synth_population_override.unwrap_or_else(|| params.synth_population_file.clone());
        (file, params.transmission_report.write)
    };

    set_data_path(PathBuf::from(env!("CARGO_MANIFEST_DIR")));

    let mut regions = RegionCache::default();
    let records = PersonRecordIterator::from_path(file)?;
    for record in records {
        create_person_from_record(context, &mut regions, record?, track_setting_codes)?;
    }
    Ok(())
}
