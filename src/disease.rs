use ixa::core_epi::prelude::*;
use ixa::prelude::*;
use ixa::{HashMap, IxaEvent};
use serde::{Deserialize, Serialize};
use strum::{EnumCount, EnumIter};

use crate::error::ModelError;
use crate::parameters::{ContextParametersExt, Params, RateFnType};
use crate::setting_code::SettingCode;

define_entity!(Person);

define_property!(struct Age(pub u8), Person);
define_property!(struct Alive(pub bool), Person, default_const = Alive(true));
define_property!(
    enum InfectionStatus {
        Susceptible,
        Infectious,
        Recovered,
    },
    Person,
    default_const = InfectionStatus::Susceptible
);

define_settings!(pub Setting for Person {
    Home = "home",
    Work = "work",
    School = "school",
    Community = "community",
});

define_regions!(pub Region {
    State = "state",
    County = "county",
});

define_modifier!(
    /// Infectiousness modifier applied on death so deceased individuals cannot transmit.
    pub Deceased
);

/// Marker type for `core_epi`'s `InfectionManager` and `TransmissionManager`.
pub struct Covid;

pub const SETTING_COUNT: usize = SettingCategory::COUNT;

pub const ALL_SETTINGS: [Setting; SETTING_COUNT] = [
    Setting::Home,
    Setting::Work,
    Setting::School,
    Setting::Community,
];

/// Serializable setting category matching the JSON configuration schema.
#[derive(Serialize, Deserialize, PartialEq, Eq, Debug, Clone, Copy, Hash, EnumCount, EnumIter)]
#[repr(u8)]
pub enum SettingCategory {
    Home = 0,
    Work,
    School,
    Community,
}

impl SettingCategory {
    #[must_use]
    pub fn to_setting(self) -> Setting {
        match self {
            SettingCategory::Home => Setting::Home,
            SettingCategory::Work => Setting::Work,
            SettingCategory::School => Setting::School,
            SettingCategory::Community => Setting::Community,
        }
    }
}

/// Emitted whenever a person is infected (seeded, imported, or transmitted).
#[derive(IxaEvent, Debug)]
pub struct TransmissionEvent {
    pub infector: Option<PersonId>,
    pub infectee: PersonId,
    pub setting_group: Option<SettingGroupId<Setting>>,
}

/// Maps `core_epi` setting group IDs back to their external `SettingCode` for reporting.
#[derive(Default)]
struct SettingCodeRegistry {
    codes: HashMap<SettingGroupId<Setting>, SettingCode>,
}

define_data_plugin!(
    SettingCodeRegistryPlugin,
    SettingCodeRegistry,
    SettingCodeRegistry::default()
);

pub fn register_setting_code(
    context: &mut Context,
    group: SettingGroupId<Setting>,
    code: SettingCode,
) {
    context
        .get_data_mut(SettingCodeRegistryPlugin)
        .codes
        .entry(group)
        .or_insert(code);
}

#[must_use]
pub fn setting_code_for_group(
    context: &Context,
    group: SettingGroupId<Setting>,
) -> Option<SettingCode> {
    context
        .get_data(SettingCodeRegistryPlugin)
        .codes
        .get(&group)
        .copied()
}

impl InfectionManager<Covid> for Context {
    type Entity = Person;
    type Details = Option<(Setting, SettingGroupId<Setting>)>;

    fn draw_infectiousness_rate_fn(
        &mut self,
        _person: PersonId,
        _details: &Self::Details,
    ) -> RateAssignment {
        RateAssignment::Library(0)
    }

    fn base_susceptibility(
        &self,
        person: PersonId,
        _infector: Option<PersonId>,
        details: &Self::Details,
    ) -> f64 {
        if self.infection_time(person).is_some() || !self.get_property::<Person, Alive>(person).0 {
            return 0.0;
        }
        match details {
            Some((setting, _)) => self.setting_susceptibility_modifier(person, *setting, details),
            None => 1.0,
        }
    }

    fn on_infected(
        &mut self,
        infector: Option<PersonId>,
        infectee: PersonId,
        details: Self::Details,
    ) {
        self.set_property(infectee, InfectionStatus::Infectious);

        if let Some(duration) = self.infectiousness_duration(infectee) {
            let recovery_time = self.get_current_time() + duration;
            self.add_plan(recovery_time, move |context| {
                context.set_property(infectee, InfectionStatus::Recovered);
            });
        }

        self.emit_event(TransmissionEvent {
            infector,
            infectee,
            setting_group: details.map(|(_, group)| group),
        });
    }
}

impl TransmissionManager<Covid> for Context {
    fn max_contact_multiplier(&self, person: PersonId) -> f64 {
        self.max_setting_multiplier::<Setting>(person)
    }

    fn evaluate_forecast(
        &self,
        person: PersonId,
        forecast: f64,
    ) -> Option<(PersonId, Self::Details)> {
        let (setting, group, multiplier) =
            self.sample_setting_with_multiplier::<Setting>(person)?;
        let total = self.intrinsic_infectiousness(person)?
            * multiplier
            * self.setting_infectiousness_modifier(person, setting);
        if !self.accept_proposal(person, total, forecast) {
            return None;
        }
        let contact = self.sample_setting_group_contact(person, group)?;
        Some((contact, Some((setting, group))))
    }
}

/// Configures setting alphas, global itinerary ratios, and the infectiousness rate library.
pub fn init_settings_and_rates(context: &mut Context) -> Result<(), ModelError> {
    let Params {
        settings_properties,
        itinerary_ratios,
        infectiousness_rate_fn,
        ..
    } = context.get_params().clone();

    for (category, props) in &settings_properties {
        context.set_setting_alpha(category.to_setting(), props.alpha);
    }

    if !itinerary_ratios.is_empty() {
        let entries = itinerary_ratios
            .iter()
            .map(|(category, &ratio)| (category.to_setting(), ratio));
        context.set_itinerary_assignment(Itinerary::new(entries));
    }

    let rate_fn = match infectiousness_rate_fn {
        RateFnType::Constant { rate, duration } => ConstantRateFn::new(rate, duration),
    };
    context.load_infectiousness_rate_library(vec![rate_fn.into()]);

    Ok(())
}

/// Schedules the transmission loop to begin at t = 0.0 so infections seeded at t < 0
/// progress through their infectious period without transmitting before t = 0.0.
pub fn init_transmission_loop(context: &mut Context) {
    if context.get_current_time() >= 0.0 {
        context.setup_transmission_loop();
    } else {
        context.add_plan(0.0, |context| {
            context.setup_transmission_loop();
        });
    }
}
