use ixa::core_epi::prelude::*;
use ixa::prelude::*;
use ixa::triggers::{ContextTriggersExt, PropertyValueCountTrigger, TimeTrigger, TriggerCriterion};
use ixa::{ExecutionPhase, HashMap, HashSet, IxaEvent};
use serde::{Deserialize, Serialize};

use crate::disease::{Age, Covid, InfectionStatus, Person, PersonId, Setting, SettingCategory};
use crate::error::ModelError;
use crate::geography::RegionSpec;
use crate::isolation::{EligibleForIsolation, TimeBasedIsolationGuidance};
use crate::parameters::{ContextParametersExt, Params};

define_rng!(InterventionRng);

pub const MAX_COMPLIANCE_SLOTS: usize = 16;

type PolicyTransmissionModifier =
    TransmissionModifier<Person, <Context as InfectionManager<Covid>>::Details>;

macro_rules! define_compliance_slots {
    ($($slot:ident = $idx:expr),+ $(,)?) => {
        $(
            define_property!(struct $slot(pub bool), Person, default_const = $slot(false));
        )+

        fn set_slot(context: &mut Context, person: PersonId, slot: usize, value: bool) {
            match slot {
                $($idx => context.set_property(person, $slot(value)),)+
                _ => panic!("compliance slot {slot} exceeds maximum ({MAX_COMPLIANCE_SLOTS})"),
            }
        }

        fn get_slot(context: &Context, person: PersonId, slot: usize) -> bool {
            match slot {
                $($idx => context.get_property::<Person, $slot>(person).0,)+
                _ => panic!("compliance slot {slot} exceeds maximum ({MAX_COMPLIANCE_SLOTS})"),
            }
        }

        fn set_itinerary_for_slot(
            context: &mut Context,
            slot: Option<usize>,
            symptom_gated: bool,
            kind: ModifierId,
            effect: ItineraryModifier<Setting>,
        ) {
            match (slot, symptom_gated) {
                (None, false) => context.set_itinerary_modifier_for(with!(Person), kind, effect),
                (None, true) => context.set_itinerary_modifier_for(
                    with!(Person, EligibleForIsolation(true)),
                    kind,
                    effect,
                ),
                $(
                    (Some($idx), false) => context.set_itinerary_modifier_for(
                        with!(Person, $slot(true)),
                        kind,
                        effect,
                    ),
                    (Some($idx), true) => context.set_itinerary_modifier_for(
                        with!(Person, $slot(true), EligibleForIsolation(true)),
                        kind,
                        effect,
                    ),
                )+
                (Some(s), _) => panic!("compliance slot {s} exceeds maximum ({MAX_COMPLIANCE_SLOTS})"),
            }
        }

        fn set_transmission_for_slot(
            context: &mut Context,
            slot: Option<usize>,
            symptom_gated: bool,
            kind: ModifierId,
            effect: PolicyTransmissionModifier,
        ) {
            match (slot, symptom_gated) {
                (None, false) => context.set_modifier(with!(Person), kind, effect),
                (None, true) => context.set_modifier(
                    with!(Person, EligibleForIsolation(true)),
                    kind,
                    effect,
                ),
                $(
                    (Some($idx), false) => context.set_modifier(
                        with!(Person, $slot(true)),
                        kind,
                        effect,
                    ),
                    (Some($idx), true) => context.set_modifier(
                        with!(Person, $slot(true), EligibleForIsolation(true)),
                        kind,
                        effect,
                    ),
                )+
                (Some(s), _) => panic!("compliance slot {s} exceeds maximum ({MAX_COMPLIANCE_SLOTS})"),
            }
        }

        /// Subscribes `on_delta(age, delta)` to track how many people currently comply with `slot`.
        pub(crate) fn subscribe_slot_counts<F>(context: &mut Context, slot: usize, on_delta: F)
        where
            F: Fn(&mut Context, u8, isize) + 'static,
        {
            match slot {
                $(
                    $idx => {
                        context.subscribe_to_event(
                            move |ctx, event: PropertyChangeEvent<Person, $slot>| {
                                if event.current.0 != event.previous.0 {
                                    let age = ctx.get_property::<Person, Age>(event.entity_id).0;
                                    let delta = if event.current.0 { 1 } else { -1 };
                                    on_delta(ctx, age, delta);
                                }
                            },
                        );
                    }
                )+
                _ => panic!("compliance slot {slot} exceeds maximum ({MAX_COMPLIANCE_SLOTS})"),
            }
        }
    };
}

define_compliance_slots!(
    AcceptsSlot0 = 0,
    AcceptsSlot1 = 1,
    AcceptsSlot2 = 2,
    AcceptsSlot3 = 3,
    AcceptsSlot4 = 4,
    AcceptsSlot5 = 5,
    AcceptsSlot6 = 6,
    AcceptsSlot7 = 7,
    AcceptsSlot8 = 8,
    AcceptsSlot9 = 9,
    AcceptsSlot10 = 10,
    AcceptsSlot11 = 11,
    AcceptsSlot12 = 12,
    AcceptsSlot13 = 13,
    AcceptsSlot14 = 14,
    AcceptsSlot15 = 15,
);

/// Shorthand for itinerary redirect rows: `"Home"` (100% redirect) or `{"Home": 0.5, "Community": 0.5}`.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(untagged)]
pub enum RedirectTarget {
    AllTo(SettingCategory),
    Split(HashMap<SettingCategory, f64>),
}

/// Infectiousness and susceptibility multipliers for a policy.
#[derive(Clone, Debug, PartialEq, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct TransmissionPolicy {
    pub factor: Option<f64>,
    pub infectiousness: Option<f64>,
    pub susceptibility: Option<f64>,
    pub settings: Vec<SettingCategory>,
}

impl TransmissionPolicy {
    #[must_use]
    pub fn infectiousness_factor(&self) -> f64 {
        self.infectiousness.or(self.factor).unwrap_or(1.0)
    }

    #[must_use]
    pub fn susceptibility_factor(&self) -> f64 {
        self.susceptibility.or(self.factor).unwrap_or(1.0)
    }

    pub fn validate(&self) -> Result<(), ModelError> {
        if self.factor.is_none() && self.infectiousness.is_none() && self.susceptibility.is_none() {
            return Err(ModelError::ModelError(
                "Transmission policy must specify `factor`, `infectiousness`, or `susceptibility`"
                    .to_string(),
            ));
        }
        let inf = self.infectiousness_factor();
        let susc = self.susceptibility_factor();
        if !(0.0..=1.0).contains(&inf) {
            return Err(ModelError::ModelError(
                "Infectiousness multiplier must be between 0 and 1".to_string(),
            ));
        }
        if !(0.0..=1.0).contains(&susc) {
            return Err(ModelError::ModelError(
                "Susceptibility multiplier must be between 0 and 1".to_string(),
            ));
        }
        if self.settings.is_empty() {
            return Err(ModelError::ModelError(
                "Transmission policy settings must not be empty".to_string(),
            ));
        }
        Ok(())
    }
}

/// Reusable policy definition referenced by name from `interventions`.
#[derive(Clone, Debug, PartialEq, Default, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Policy {
    /// Setting whose group location scopes this policy (omitted = residents).
    pub by_setting: Option<SettingCategory>,
    /// Itinerary redirects keyed by source setting.
    #[serde(default)]
    pub redirect: HashMap<SettingCategory, RedirectTarget>,
    /// Whether redirecting 100% out of a setting also deactivates active group membership.
    #[serde(default)]
    pub deactivate: bool,
    /// Optional infectiousness/susceptibility multipliers.
    pub transmission: Option<TransmissionPolicy>,
    /// Optional symptom-gated isolation timing.
    pub isolation: Option<TimeBasedIsolationGuidance>,
}

impl Policy {
    pub fn validate(&self, name: &str) -> Result<(), ModelError> {
        for (&from, target) in &self.redirect {
            match target {
                RedirectTarget::AllTo(_) => {}
                RedirectTarget::Split(splits) => {
                    let mut sum = 0.0;
                    for &share in splits.values() {
                        if !(0.0..=1.0).contains(&share) {
                            return Err(ModelError::ModelError(format!(
                                "Policy {name:?} redirect share out of [0, 1] for {from:?}"
                            )));
                        }
                        sum += share;
                    }
                    if sum > 1.0 + 1e-12 {
                        return Err(ModelError::ModelError(format!(
                            "Policy {name:?} redirect shares for {from:?} sum to {sum} (> 1.0)"
                        )));
                    }
                }
            }
        }
        if let Some(tx) = &self.transmission {
            tx.validate()?;
        }
        if let Some(iso) = &self.isolation
            && (iso.delay_symptoms_to_isolation < 0.0
                || iso.minimum_isolation_duration < 0.0
                || iso.post_symptoms_isolation_duration < 0.0)
        {
            return Err(ModelError::ModelError(format!(
                "Policy {name:?} isolation durations and delays must be non-negative"
            )));
        }
        Ok(())
    }

    fn build_itinerary(&self) -> (Option<ItineraryModifier<Setting>>, Vec<Setting>) {
        if self.redirect.is_empty() {
            return (None, Vec::new());
        }
        let mut modifier = ItineraryModifier::new();
        let mut zeroed = Vec::new();
        for (&from_cat, target) in &self.redirect {
            let from = from_cat.to_setting();
            let mut redirected = 0.0;
            match target {
                RedirectTarget::AllTo(to_cat) => {
                    let to = to_cat.to_setting();
                    if to != from {
                        modifier = modifier.redirect(from, to, 1.0);
                        redirected = 1.0;
                    }
                }
                RedirectTarget::Split(splits) => {
                    for (&to_cat, &share) in splits {
                        let to = to_cat.to_setting();
                        if to != from && share > 0.0 {
                            modifier = modifier.redirect(from, to, share);
                            redirected += share;
                        }
                    }
                }
            }
            if redirected >= 1.0 - 1e-12 {
                zeroed.push(from);
            }
        }
        (Some(modifier), zeroed)
    }

    fn build_transmission(&self) -> Option<PolicyTransmissionModifier> {
        let tx = self.transmission.as_ref()?;
        let kinds: Vec<Setting> = tx.settings.iter().map(|s| s.to_setting()).collect();
        Some(
            TransmissionModifier::new()
                .infectiousness(tx.infectiousness_factor())
                .susceptibility(tx.susceptibility_factor())
                .in_settings(kinds),
        )
    }

    fn lookup_setting(&self) -> Setting {
        self.by_setting
            .map_or(Setting::Home, SettingCategory::to_setting)
    }
}

fn default_acceptance() -> f64 {
    1.0
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum TriggerSpec {
    Time {
        start: f64,
        duration: f64,
    },
    Periodic {
        start: f64,
        duration: f64,
        period: f64,
    },
    InfectionPrevalence {
        threshold: usize,
    },
}

/// One scheduled activation of a named policy in a region.
#[derive(Clone, PartialEq, Debug, Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
pub struct Intervention {
    pub policy: String,
    #[serde(default)]
    pub region: RegionSpec,
    #[serde(default = "default_acceptance")]
    pub acceptance: f64,
    pub start: Option<f64>,
    pub duration: Option<f64>,
    pub every: Option<f64>,
    pub threshold: Option<usize>,
}

impl Intervention {
    pub fn trigger(&self) -> Result<TriggerSpec, ModelError> {
        match (self.start, self.duration, self.every, self.threshold) {
            (Some(start), Some(duration), Some(period), None) => Ok(TriggerSpec::Periodic {
                start,
                duration,
                period,
            }),
            (Some(start), Some(duration), None, None) => Ok(TriggerSpec::Time { start, duration }),
            (None, None, None, Some(threshold)) => {
                Ok(TriggerSpec::InfectionPrevalence { threshold })
            }
            _ => Err(ModelError::ModelError(format!(
                "Intervention for policy {:?} must specify either `start`+`duration` (with optional `every`) or `threshold`",
                self.policy
            ))),
        }
    }

    pub fn validate(&self) -> Result<(), ModelError> {
        if !(0.0..=1.0).contains(&self.acceptance) {
            return Err(ModelError::ModelError(
                "Intervention acceptance must be between 0 and 1".to_string(),
            ));
        }
        match self.trigger()? {
            TriggerSpec::Time { start, duration } => {
                if !start.is_finite() || start < 0.0 {
                    return Err(ModelError::ModelError(
                        "start must be finite and non-negative".to_string(),
                    ));
                }
                if !duration.is_finite() || duration <= 0.0 {
                    return Err(ModelError::ModelError(
                        "duration must be finite and positive".to_string(),
                    ));
                }
            }
            TriggerSpec::Periodic {
                start,
                duration,
                period,
            } => {
                if !start.is_finite() || start < 0.0 {
                    return Err(ModelError::ModelError(
                        "start must be finite and non-negative".to_string(),
                    ));
                }
                if !duration.is_finite() || duration <= 0.0 {
                    return Err(ModelError::ModelError(
                        "duration must be finite and positive".to_string(),
                    ));
                }
                if !period.is_finite() || period < duration {
                    return Err(ModelError::ModelError(
                        "every (period) must be finite and >= duration".to_string(),
                    ));
                }
            }
            TriggerSpec::InfectionPrevalence { threshold } => {
                if threshold == 0 {
                    return Err(ModelError::ModelError(
                        "threshold must be positive".to_string(),
                    ));
                }
            }
        }
        Ok(())
    }

    pub fn validate_overlap(&self, other: &Self) -> Result<(), ModelError> {
        if self.policy != other.policy || self.region != other.region {
            return Ok(());
        }
        match (self.trigger()?, other.trigger()?) {
            (
                TriggerSpec::Time {
                    start: sa,
                    duration: da,
                },
                TriggerSpec::Time {
                    start: sb,
                    duration: db,
                },
            ) => {
                if sa < sb + db && sb < sa + da {
                    return Err(ModelError::ModelError(format!(
                        "Interventions for policy {:?} in {} overlap in time",
                        self.policy, self.region
                    )));
                }
                Ok(())
            }
            _ => Err(ModelError::ModelError(format!(
                "Interventions for policy {:?} in {} may overlap in time",
                self.policy, self.region
            ))),
        }
    }
}

#[derive(IxaEvent, Debug)]
struct PolicyEvent {
    active: bool,
    index: usize,
}

#[derive(Clone)]
struct CompiledPolicy {
    name: String,
    kind: ModifierId,
    slot: Option<usize>,
    policy: Policy,
    zeroed_settings: Vec<Setting>,
}

#[derive(Default)]
struct InterventionState {
    policies: Vec<CompiledPolicy>,
    policy_index: HashMap<String, usize>,
    interventions: Vec<(usize, Intervention)>,
    /// Active `(policy_idx, Option<RegionId>)` pairs (`None` = Everywhere).
    active: HashSet<(usize, Option<RegionId>)>,
    report_interventions: bool,
}

define_data_plugin!(
    InterventionStatePlugin,
    InterventionState,
    InterventionState::default()
);

/// Returns `(policy_name, compliance_slot, is_symptom_gated)` for every policy tracked by a slot.
pub(crate) fn reported_policies(context: &Context) -> Vec<(String, usize, bool)> {
    context
        .get_data(InterventionStatePlugin)
        .policies
        .iter()
        .filter_map(|p| Some((p.name.clone(), p.slot?, p.policy.isolation.is_some())))
        .collect()
}

fn scope_itinerary(
    modifier: ItineraryModifier<Setting>,
    by_setting: Option<SettingCategory>,
    region: Option<RegionId>,
) -> ItineraryModifier<Setting> {
    match (by_setting, region) {
        (Some(setting), Some(region)) => modifier.where_setting_in(setting.to_setting(), [region]),
        (None, Some(region)) => modifier.for_residents_of([region]),
        (_, None) => modifier,
    }
}

fn scope_transmission(
    modifier: PolicyTransmissionModifier,
    region: Option<RegionId>,
) -> PolicyTransmissionModifier {
    match region {
        Some(region) => modifier.for_residents_of([region]),
        None => modifier,
    }
}

fn people_in_scope(
    context: &Context,
    lookup_setting: Setting,
    region: Option<RegionId>,
) -> Vec<(PersonId, Option<RegionId>)> {
    match region {
        Some(region) => {
            let mut result = Vec::new();
            for &group in context.setting_groups_in_region(lookup_setting, region) {
                let group_region = context.setting_group_region(group).or(Some(region));
                for person in context.setting_group_members_iter(group) {
                    result.push((person, group_region));
                }
            }
            result
        }
        None => context
            .get_entity_iterator::<Person>()
            .map(|p| (p, context.entity_region(p)))
            .collect(),
    }
}

fn is_covered_by_active(
    context: &Context,
    policy_idx: usize,
    person_region: Option<RegionId>,
) -> bool {
    context
        .get_data(InterventionStatePlugin)
        .active
        .iter()
        .any(|&(active_idx, active_region)| {
            if active_idx != policy_idx {
                return false;
            }
            match (active_region, person_region) {
                (None, _) => true,
                (Some(outer), Some(inner)) => context.region_contains(outer, inner),
                (Some(_), None) => false,
            }
        })
}

fn activate_intervention(context: &mut Context, intervention_index: usize) {
    let (policy_idx, intervention, compiled) = {
        let state = context.get_data(InterventionStatePlugin);
        let (policy_idx, intervention) = state.interventions[intervention_index].clone();
        (policy_idx, intervention, state.policies[policy_idx].clone())
    };

    let region = match intervention.region {
        RegionSpec::All => None,
        spec => match spec.to_region_id(context) {
            Some(r) => Some(r),
            None => return,
        },
    };

    context
        .get_data_mut(InterventionStatePlugin)
        .active
        .insert((policy_idx, region));

    let symptom_gated = compiled.policy.isolation.is_some();
    let deactivates = compiled.policy.deactivate && !compiled.zeroed_settings.is_empty();

    if compiled.slot.is_some() || deactivates {
        let people = people_in_scope(context, compiled.policy.lookup_setting(), region);
        for (person, _) in people {
            let accepts = if (intervention.acceptance - 1.0).abs() <= f64::EPSILON {
                true
            } else {
                context.sample_bool(InterventionRng, intervention.acceptance)
            };
            if let Some(slot) = compiled.slot {
                set_slot(context, person, slot, accepts);
            }
            if deactivates {
                let should_deactivate = if symptom_gated {
                    accepts
                        && context
                            .get_property::<Person, EligibleForIsolation>(person)
                            .0
                } else {
                    accepts
                };
                for &setting in &compiled.zeroed_settings {
                    if should_deactivate {
                        context.deactivate_setting_member_for(person, setting, compiled.kind);
                    } else {
                        context.activate_setting_member_for(person, setting, compiled.kind);
                    }
                }
            }
        }
    }

    let (it_mod, _) = compiled.policy.build_itinerary();
    if let Some(it_mod) = it_mod {
        let scoped = scope_itinerary(it_mod, compiled.policy.by_setting, region);
        set_itinerary_for_slot(context, compiled.slot, symptom_gated, compiled.kind, scoped);
    }
    if let Some(tx_mod) = compiled.policy.build_transmission() {
        let scoped = scope_transmission(tx_mod, region);
        set_transmission_for_slot(context, compiled.slot, symptom_gated, compiled.kind, scoped);
    }
}

fn deactivate_intervention(context: &mut Context, intervention_index: usize) {
    let (policy_idx, intervention, compiled, report_interventions) = {
        let state = context.get_data(InterventionStatePlugin);
        let (policy_idx, intervention) = state.interventions[intervention_index].clone();
        (
            policy_idx,
            intervention,
            state.policies[policy_idx].clone(),
            state.report_interventions,
        )
    };

    let region = match intervention.region {
        RegionSpec::All => None,
        spec => match spec.to_region_id(context) {
            Some(r) => Some(r),
            None => return,
        },
    };

    context
        .get_data_mut(InterventionStatePlugin)
        .active
        .remove(&(policy_idx, region));

    let symptom_gated = compiled.policy.isolation.is_some();
    if !compiled.policy.redirect.is_empty() {
        let clear = scope_itinerary(ItineraryModifier::new(), compiled.policy.by_setting, region);
        set_itinerary_for_slot(context, compiled.slot, symptom_gated, compiled.kind, clear);
    }
    if compiled.policy.transmission.is_some() {
        let clear = scope_transmission(TransmissionModifier::new(), region);
        set_transmission_for_slot(context, compiled.slot, symptom_gated, compiled.kind, clear);
    }

    let deactivates = compiled.policy.deactivate && !compiled.zeroed_settings.is_empty();
    let clear_slots = report_interventions && compiled.slot.is_some();
    if clear_slots || deactivates {
        let people = people_in_scope(context, compiled.policy.lookup_setting(), region);
        for (person, person_region) in people {
            if !is_covered_by_active(context, policy_idx, person_region) {
                if let Some(slot) = compiled.slot.filter(|_| clear_slots) {
                    set_slot(context, person, slot, false);
                }
                if deactivates {
                    for &setting in &compiled.zeroed_settings {
                        context.activate_setting_member_for(person, setting, compiled.kind);
                    }
                }
            }
        }
    }
}

fn schedule_periodic_intervention(
    context: &mut Context,
    intervention_index: usize,
    start: f64,
    duration: f64,
    period: f64,
) {
    context.add_passive_plan(start, move |ctx| {
        activate_intervention(ctx, intervention_index);
        ctx.add_passive_plan(start + duration, move |ctx| {
            deactivate_intervention(ctx, intervention_index);
        });
        schedule_periodic_intervention(ctx, intervention_index, start + period, duration, period);
    });
}

pub fn init(context: &mut Context) -> Result<(), ModelError> {
    let Params {
        policies,
        interventions,
        intervention_report,
        ..
    } = context.get_params().clone();

    let report_interventions = intervention_report.write;

    // Determine which policies need a compliance slot (partial acceptance or reporting)
    // and which can use the static `.clock_time(start..end)` fast path.
    let mut needs_slot: HashMap<String, bool> = HashMap::default();
    let mut geo_counts: HashMap<(String, RegionSpec), usize> = HashMap::default();
    let mut static_eligible: HashMap<String, bool> = HashMap::default();

    for intervention in &interventions {
        *geo_counts
            .entry((intervention.policy.clone(), intervention.region))
            .or_insert(0) += 1;

        let partial = (intervention.acceptance - 1.0).abs() > f64::EPSILON;
        if partial || report_interventions {
            needs_slot.insert(intervention.policy.clone(), true);
        }

        let policy = &policies[&intervention.policy];
        let is_static = !report_interventions
            && !partial
            && !policy.deactivate
            && policy.isolation.is_none()
            && matches!(intervention.trigger()?, TriggerSpec::Time { .. });
        static_eligible
            .entry(intervention.policy.clone())
            .and_modify(|ok| *ok &= is_static)
            .or_insert(is_static);
    }
    for ((name, _), &count) in &geo_counts {
        if count > 1 {
            static_eligible.insert(name.clone(), false);
        }
    }

    // Compile each referenced policy once with a runtime ModifierId and optional compliance slot.
    let mut next_slot = 0usize;
    let mut compiled_policies = Vec::new();
    let mut policy_index = HashMap::default();
    let mut has_isolation = false;

    let mut referenced: Vec<String> = interventions
        .iter()
        .map(|i| i.policy.clone())
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    referenced.sort();

    for name in referenced {
        let policy = policies[&name].clone();
        if policy.isolation.is_some() {
            has_isolation = true;
        }
        let (_, zeroed_settings) = policy.build_itinerary();
        let kind = context.add_modifier_kind(&format!("policy:{name}"));
        let slot = if needs_slot.get(&name).copied().unwrap_or(false) {
            if next_slot >= MAX_COMPLIANCE_SLOTS {
                return Err(ModelError::ModelError(format!(
                    "At most {MAX_COMPLIANCE_SLOTS} partial-acceptance/reported policies are supported"
                )));
            }
            let s = next_slot;
            next_slot += 1;
            Some(s)
        } else {
            None
        };
        let idx = compiled_policies.len();
        policy_index.insert(name.clone(), idx);
        compiled_policies.push(CompiledPolicy {
            name,
            kind,
            slot,
            policy,
            zeroed_settings,
        });
    }

    let indexed_interventions: Vec<(usize, Intervention)> = interventions
        .into_iter()
        .map(|i| (policy_index[&i.policy], i))
        .collect();

    {
        let state = context.get_data_mut(InterventionStatePlugin);
        state.policies = compiled_policies.clone();
        state.policy_index = policy_index;
        state.interventions = indexed_interventions.clone();
        state.report_interventions = report_interventions;
    }

    let mut has_event_triggers = false;
    for (index, (policy_idx, intervention)) in indexed_interventions.into_iter().enumerate() {
        let compiled = &compiled_policies[policy_idx];
        let trigger = intervention.trigger()?;

        if static_eligible
            .get(&compiled.name)
            .copied()
            .unwrap_or(false)
            && let TriggerSpec::Time { start, duration } = trigger
        {
            let region = intervention.region.get_or_create_region_id(context);
            let range = start..(start + duration);
            let (it_mod, _) = compiled.policy.build_itinerary();
            if let Some(it_mod) = it_mod {
                let scoped = scope_itinerary(
                    it_mod.clock_time(range.clone()),
                    compiled.policy.by_setting,
                    region,
                );
                set_itinerary_for_slot(context, None, false, compiled.kind, scoped);
            }
            if let Some(tx_mod) = compiled.policy.build_transmission() {
                let scoped = scope_transmission(tx_mod.clock_time(range), region);
                set_transmission_for_slot(context, None, false, compiled.kind, scoped);
            }
            continue;
        }

        match trigger {
            TriggerSpec::Periodic {
                start,
                duration,
                period,
            } => {
                schedule_periodic_intervention(context, index, start, duration, period);
            }
            TriggerSpec::Time { start, duration } => {
                has_event_triggers = true;
                context.register_trigger(
                    TimeTrigger::at_phase(start, ExecutionPhase::Last).emit_value(PolicyEvent {
                        active: true,
                        index,
                    }),
                );
                context.register_trigger(
                    TimeTrigger::at_phase(start + duration, ExecutionPhase::Last).emit_value(
                        PolicyEvent {
                            active: false,
                            index,
                        },
                    ),
                );
            }
            TriggerSpec::InfectionPrevalence { threshold } => {
                has_event_triggers = true;
                context.register_trigger(
                    PropertyValueCountTrigger::<Person, InfectionStatus>::increases_to(
                        InfectionStatus::Infectious,
                        threshold,
                    )
                    .emit_value(PolicyEvent {
                        active: true,
                        index,
                    }),
                );
                context.register_trigger(
                    PropertyValueCountTrigger::<Person, InfectionStatus>::decreases_to(
                        InfectionStatus::Infectious,
                        threshold,
                    )
                    .emit_value(PolicyEvent {
                        active: false,
                        index,
                    }),
                );
            }
        }
    }

    if has_event_triggers {
        context.subscribe_to_event(|context, event: PolicyEvent| {
            if event.active {
                activate_intervention(context, event.index);
            } else {
                deactivate_intervention(context, event.index);
            }
        });
    }

    if has_isolation {
        context.subscribe_to_event(
            |context, event: PropertyChangeEvent<Person, EligibleForIsolation>| {
                let person = event.entity_id;
                let iso_policies: Vec<(usize, ModifierId, Option<usize>, Vec<Setting>)> = context
                    .get_data(InterventionStatePlugin)
                    .policies
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| {
                        p.policy.isolation.is_some()
                            && p.policy.deactivate
                            && !p.zeroed_settings.is_empty()
                    })
                    .map(|(idx, p)| (idx, p.kind, p.slot, p.zeroed_settings.clone()))
                    .collect();

                let person_region = context.entity_region(person);
                for (policy_idx, kind, slot, zeroed) in iso_policies {
                    let accepts = slot.is_none_or(|s| get_slot(context, person, s));
                    let should_deactivate = event.current.0
                        && accepts
                        && is_covered_by_active(context, policy_idx, person_region);
                    if should_deactivate || !event.current.0 {
                        for setting in zeroed {
                            if should_deactivate {
                                context.deactivate_setting_member_for(person, setting, kind);
                            } else {
                                context.activate_setting_member_for(person, setting, kind);
                            }
                        }
                    }
                }
            },
        );
    }

    Ok(())
}
