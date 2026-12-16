use ixa::{HashMap, HashMapExt, data_structures::entity_map::EntityMap, prelude::*};
use serde::{Deserialize, Serialize};
use smallvec::SmallVec;
use std::{
    any::{Any, TypeId},
    fmt::Debug,
    ops::{Index, IndexMut},
};
use strum::{EnumCount as EnumCountMacro, EnumIter, IntoEnumIterator};

use crate::itinerary_manager::ContextItineraryModifierExt;
use crate::itinerary_manager::ItineraryModifier;
pub(crate) use crate::{
    ContextParametersExt, Params,
    error::ModelError,
    population_loader::{Itinerary, Person, PersonId},
    setting_code::SettingCode,
};

pub enum SettingMembershipMethod {
    EventDriven,
    Static,
    None,
}

pub trait EventListenerStorage: Any {
    fn as_any(&self) -> &dyn Any;
    fn as_any_mut(&mut self) -> &mut dyn Any;
}

struct EventListener<P: IndexableProperty<Person>> {
    // Use fully qualified syntax for the associated type because type aliases do not have type checking
    event_listener_property_map: HashMap<P, Vec<EventListenerId<PropertyChangeEvent<Person, P>>>>,
}

impl<P: IndexableProperty<Person>> EventListenerStorage for EventListener<P> {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn as_any_mut(&mut self) -> &mut dyn Any {
        self
    }
}

#[derive(Default)]
struct EventListenerContainer {
    event_listener_map: HashMap<TypeId, Box<dyn EventListenerStorage>>,
}

impl EventListenerContainer {
    fn get_event_listener_storage_mut<P: IndexableProperty<Person>>(
        &mut self,
    ) -> Option<&mut EventListener<P>> {
        let type_id = TypeId::of::<P>();
        self.event_listener_map
            .get_mut(&type_id)
            .and_then(|storage| storage.as_any_mut().downcast_mut::<EventListener<P>>())
    }

    fn add_event_listener_id<P: IndexableProperty<Person>>(
        &mut self,
        property: P,
        listener_id: EventListenerId<PropertyChangeEvent<Person, P>>,
    ) {
        let type_id = TypeId::of::<P>();
        let storage = self.event_listener_map.entry(type_id).or_insert_with(|| {
            Box::new(EventListener::<P> {
                event_listener_property_map: HashMap::new(),
            })
        });
        let event_listener = storage
            .as_any_mut()
            .downcast_mut::<EventListener<P>>()
            .expect("Failed to downcast to EventListener<P>");
        event_listener
            .event_listener_property_map
            .entry(property)
            .or_default()
            .push(listener_id);
    }

    fn remove_event_listener_ids<P: IndexableProperty<Person>>(
        &mut self,
        property: P,
    ) -> Option<Vec<EventListenerId<PropertyChangeEvent<Person, P>>>> {
        self.get_event_listener_storage_mut::<P>()
            .and_then(|storage| storage.event_listener_property_map.remove(&property))
    }
}

define_data_plugin!(
    EventListenerPlugin,
    EventListenerContainer,
    EventListenerContainer::default()
);

define_rng!(SettingRng);

const NOT_A_MEMBER: u32 = u32::MAX;

/// An index of settings as represented by their setting codes. Each setting code gets a dense
/// index into `active_members` and `all_counts`. Only active membership changes over a run, so for
/// all members we keep just the count.
#[derive(Default)]
pub struct SettingMembership {
    indices: HashMap<SettingCode, u32>,
    active_members: Vec<Vec<PersonId>>,
    /// Number of people in each setting by base itinerary, active or not. Only the count is needed:
    /// it bounds the setting's multiplier when forecasting, and modifiers never grow membership.
    all_counts: Vec<u32>,
    /// Each person's position in their active settings' member lists, by category. A person belongs
    /// to at most one setting per category.
    positions: EntityMap<Person, [u32; SETTING_COUNT]>,
}
impl SettingMembership {
    fn get_or_create_index(&mut self, setting_code: SettingCode) -> u32 {
        let next = self.indices.len() as u32;
        let index = *self.indices.entry(setting_code).or_insert(next);
        if index == next {
            self.active_members.push(Vec::new());
            self.all_counts.push(0);
        }
        index
    }

    fn add_members(&mut self, setting_codes: &[Option<SettingCode>], person_id: PersonId) {
        for setting_code in setting_codes
            .iter()
            .filter_map(|&setting_code| setting_code)
        {
            if self.insert_active(setting_code, person_id) {
                let index = self.indices[&setting_code];
                self.all_counts[index as usize] += 1;
            }
        }
    }

    /// Returns whether the person was newly added.
    fn insert_active(&mut self, setting_code: SettingCode, person_id: PersonId) -> bool {
        let category = setting_code.category();
        let index = self.get_or_create_index(setting_code);
        let position = &mut self
            .positions
            .get_or_insert(person_id, [NOT_A_MEMBER; SETTING_COUNT])[category];
        if *position != NOT_A_MEMBER {
            return false;
        }
        let members = &mut self.active_members[index as usize];
        *position = members.len() as u32;
        members.push(person_id);
        true
    }

    fn remove_active(&mut self, setting_code: SettingCode, person_id: PersonId) {
        let category = setting_code.category();
        let Some(&index) = self.indices.get(&setting_code) else {
            return;
        };
        let Some(positions) = self.positions.get_mut(person_id) else {
            return;
        };
        let position = positions[category];
        if position == NOT_A_MEMBER {
            return;
        }
        let members = &mut self.active_members[index as usize];
        // The position is per category, so it only identifies this person within the setting
        // they are actually active in. Removing them from a different setting would corrupt it.
        assert!(
            members.get(position as usize) == Some(&person_id),
            "Person {person_id} is not an active member of {setting_code:?}"
        );
        positions[category] = NOT_A_MEMBER;
        members.swap_remove(position as usize);
        if let Some(&moved) = members.get(position as usize) {
            self.positions.get_mut(moved).unwrap()[category] = position;
        }
    }

    fn get_active_members(&self, setting_code: SettingCode) -> Option<&Vec<PersonId>> {
        let index = *self.indices.get(&setting_code)?;
        Some(&self.active_members[index as usize])
    }

    fn active_member_count(&self, setting_code: SettingCode) -> usize {
        self.indices
            .get(&setting_code)
            .map(|&index| self.active_members[index as usize].len())
            .unwrap_or(0)
    }

    fn all_member_count(&self, setting_code: SettingCode) -> usize {
        self.indices
            .get(&setting_code)
            .map(|&index| self.all_counts[index as usize] as usize)
            .unwrap_or(0)
    }
}

// Built from everyone's itinerary on first use, then kept up to date as people are added to or
// removed from settings.
define_data_plugin!(SettingMembershipPlugin, SettingMembership, |context| {
    let mut membership = SettingMembership::default();
    let person_iter = context.get_entity_iterator::<Person>();

    for person_id in person_iter {
        let itinerary: Itinerary = context.get_property(person_id);
        membership.add_members(&itinerary.setting_ids, person_id);
    }

    membership
});

#[derive(
    Serialize, Deserialize, PartialEq, Debug, Clone, Copy, Hash, Eq, EnumCountMacro, EnumIter,
)]
#[repr(u8)]
pub enum SettingCategory {
    Home = 0,
    Work,
    School,
    Community,
}

impl<T> Index<SettingCategory> for [T; SETTING_COUNT] {
    type Output = T;
    fn index(&self, index: SettingCategory) -> &Self::Output {
        &self[index as usize]
    }
}

impl<T> IndexMut<SettingCategory> for [T; SETTING_COUNT] {
    fn index_mut(&mut self, index: SettingCategory) -> &mut Self::Output {
        &mut self[index as usize]
    }
}

pub const SETTING_COUNT: usize = SettingCategory::COUNT;

define_global_property!(SettingAlphas, [f64; SETTING_COUNT]);
define_global_property!(SettingRatios, [f64; SETTING_COUNT]);

trait ContextSettingExtPrivate:
    PluginContext + ContextEntitiesExt + ContextParametersExt + ContextItineraryModifierExt
{
    #[allow(dead_code)]
    fn get_setting_ratio(&self, setting_category: SettingCategory) -> Result<f64, ModelError> {
        let ratios = self.get_global_property_value(SettingRatios).unwrap();
        Ok(ratios[setting_category])
    }

    fn get_setting_alpha(&self, setting_category: SettingCategory) -> Result<f64, ModelError> {
        let alphas = self.get_global_property_value(SettingAlphas).unwrap();
        Ok(alphas[setting_category])
    }

    fn get_active_setting_size_internal(&self, setting: SettingCode) -> usize {
        let membership = self.get_data(SettingMembershipPlugin);
        membership.active_member_count(setting)
    }

    fn get_all_setting_size_internal(&self, setting: SettingCode) -> usize {
        let membership = self.get_data(SettingMembershipPlugin);
        membership.all_member_count(setting)
    }

    #[allow(clippy::type_complexity)]
    fn get_active_settings_for_person_internal(
        &self,
        person_id: PersonId,
    ) -> Result<SmallVec<[(SettingCode, f64, f64); SETTING_COUNT]>, ModelError> {
        let mut active_settings = SmallVec::<[(SettingCode, f64, f64); SETTING_COUNT]>::new();
        let setting_ids = self
            .get_property::<Person, Itinerary>(person_id)
            .setting_ids;
        let itinerary_ratios = self.get_itinerary(person_id);

        for category in SettingCategory::iter() {
            if let Some(id) = setting_ids[category] {
                let ratio = itinerary_ratios[category];
                if ratio > 0.0 {
                    let multiplier = self.calculate_active_multiplier(id)?;
                    active_settings.push((id, ratio, multiplier));
                }
            }
        }
        Ok(active_settings)
    }

    #[allow(clippy::type_complexity)]
    fn get_all_settings_for_person_internal(
        &self,
        person_id: PersonId,
    ) -> Result<SmallVec<[(SettingCode, f64, f64); SETTING_COUNT]>, ModelError> {
        let mut all_settings = SmallVec::<[(SettingCode, f64, f64); SETTING_COUNT]>::new();
        let setting_ids = self
            .get_property::<Person, Itinerary>(person_id)
            .setting_ids;
        let itinerary_ratios = self
            .get_property::<Person, Itinerary>(person_id)
            .itinerary_ratios;

        for category in SettingCategory::iter() {
            if let Some(id) = setting_ids[category] {
                let ratio = itinerary_ratios[category];
                if ratio > 0.0 {
                    let multiplier = self.calculate_all_multiplier(id)?;
                    all_settings.push((id, ratio, multiplier));
                }
            }
        }
        Ok(all_settings)
    }

    fn calculate_active_multiplier(&self, setting: SettingCode) -> Result<f64, ModelError> {
        let alpha = self.get_setting_alpha(setting.category())?;
        match alpha {
            0.0 => {
                // (n-1)^0 = 1
                Ok(1.0)
            }
            1.0 => {
                let size = self.get_active_setting_size_internal(setting);
                Ok((size - 1) as f64)
            }
            alpha => {
                let size = self.get_active_setting_size_internal(setting);
                let size = (size - 1) as f64;
                Ok(size.powf(alpha))
            }
        }
    }

    fn calculate_all_multiplier(&self, setting: SettingCode) -> Result<f64, ModelError> {
        let alpha = self.get_setting_alpha(setting.category())?;
        match alpha {
            0.0 => {
                // (n-1)^0 = 1
                Ok(1.0)
            }
            1.0 => {
                let size = self.get_all_setting_size_internal(setting);
                Ok((size - 1) as f64)
            }
            alpha => {
                let size = self.get_all_setting_size_internal(setting);
                let size = (size - 1) as f64;
                Ok(size.powf(alpha))
            }
        }
    }
}
impl ContextSettingExtPrivate for Context {}

#[allow(private_bounds)]
pub trait ContextSettingExt:
    PluginContext
    + ContextEntitiesExt
    + ContextSettingExtPrivate
    + ContextParametersExt
    + ContextItineraryModifierExt
{
    fn register_setting_global_properties(&mut self) {
        let Params {
            settings_properties,
            itinerary_ratios,
            ..
        } = self.get_params().clone();
        self.set_global_property_value(
            SettingAlphas,
            [
                settings_properties
                    .get(&SettingCategory::Home)
                    .unwrap()
                    .alpha,
                settings_properties
                    .get(&SettingCategory::Work)
                    .unwrap()
                    .alpha,
                settings_properties
                    .get(&SettingCategory::School)
                    .unwrap()
                    .alpha,
                settings_properties
                    .get(&SettingCategory::Community)
                    .unwrap()
                    .alpha,
            ],
        )
        .unwrap();
        self.set_global_property_value(
            SettingRatios,
            [
                *itinerary_ratios.get(&SettingCategory::Home).unwrap(),
                *itinerary_ratios.get(&SettingCategory::Work).unwrap(),
                *itinerary_ratios.get(&SettingCategory::School).unwrap(),
                *itinerary_ratios.get(&SettingCategory::Community).unwrap(),
            ],
        )
        .unwrap();
    }

    fn get_setting_size(&self, setting: SettingCode) -> usize {
        let membership = self.get_data(SettingMembershipPlugin);
        membership.active_member_count(setting)
    }

    #[allow(clippy::type_complexity)]
    fn get_settings_for_person(
        &self,
        person_id: PersonId,
    ) -> Result<SmallVec<[(SettingCode, f64, f64); SETTING_COUNT]>, ModelError> {
        self.get_active_settings_for_person_internal(person_id)
    }

    fn calculate_current_infectiousness_multiplier_for_person(&self, person_id: PersonId) -> f64 {
        // active settings is a vector of (setting_id, ratio, multiplier) for the person.
        // When iterating through this vector s.0 refers to the setting_id, s.1 refers to ratio of time the person spends in the setting
        // and s.2 refers to the multiplier for that setting based on its size and alpha.
        let active_settings = self
            .get_active_settings_for_person_internal(person_id)
            .unwrap();
        let mut current_inf = 0.0;
        let mut sum_ratio = 0.0;
        // we calculate sum of ratios to normalize weights
        for (_, ratio, _) in active_settings.iter() {
            sum_ratio += ratio;
        }
        // Current infectiousness multiplier is the weighted average of the setting specific multipliers
        // where weights are given by the ratio of time spent in each setting normalized by the sum of ratios
        // across active settings.
        if sum_ratio > 0.0 {
            for (_, ratio, multiplier) in active_settings.iter() {
                current_inf += multiplier * (ratio / sum_ratio);
            }
        }
        current_inf
    }

    fn calculate_max_infectiousness_multiplier_for_person(&self, person_id: PersonId) -> f64 {
        // active settings is a vector of (setting_id, ratio, multiplier) for the person.
        // When iterating through this vector s.0 refers to the setting_id, s.1 refers to ratio of time the person spends in the setting
        // and s.2 refers to the multiplier for that setting based on its size and alpha.
        let active_settings = self
            .get_all_settings_for_person_internal(person_id)
            .unwrap();
        let mut max_inf = 0.0;
        for (_, _, multiplier) in active_settings.iter() {
            max_inf = f64::max(max_inf, *multiplier);
        }
        max_inf
    }

    fn sample_person_from_setting(&self, setting: SettingCode) -> Result<PersonId, ModelError> {
        let membership = self.get_data(SettingMembershipPlugin);
        let members = membership.get_active_members(setting).ok_or_else(|| {
            ModelError::ModelError(format!("No members found for setting: {:?}", setting))
        })?;
        let idx = self.sample_range(SettingRng, 0..members.len());
        Ok(members[idx])
    }

    fn sample_from_setting_with_exclusion(
        &self,
        person_id: PersonId,
        setting: SettingCode,
    ) -> Result<Option<PersonId>, ModelError> {
        if self.get_active_setting_size_internal(setting) == 1 {
            return Ok(None);
        }
        loop {
            let sampled_person = self.sample_person_from_setting(setting)?;
            if sampled_person != person_id {
                return Ok(Some(sampled_person));
            }
        }
    }

    fn sample_active_setting(&self, person_id: PersonId) -> Result<SettingCode, ModelError> {
        let active_settings = self
            .get_active_settings_for_person_internal(person_id)
            .unwrap();
        let mut weights_vec = vec![];
        for setting in active_settings.iter() {
            let ratio = setting.1;
            let multiplier = setting.2;
            weights_vec.push(ratio * multiplier);
        }
        let sum_weights: f64 = weights_vec.iter().sum();
        if sum_weights > 0.0 {
            let setting_index = self.sample_weighted(SettingRng, &weights_vec);
            Ok(active_settings[setting_index].0)
        } else {
            let setting_index = self.sample_range(SettingRng, 0..active_settings.len());
            Ok(active_settings[setting_index].0)
        }
    }

    fn add_person_to_settings(
        &mut self,
        person_id: PersonId,
        home_id: Option<SettingCode>,
        work_id: Option<SettingCode>,
        school_id: Option<SettingCode>,
        community_id: Option<SettingCode>,
    ) {
        let setting_ids = [
            // Keep this ordering in sync with the SettingCategory enum, which is used to index into
            // this array.
            home_id,
            work_id,
            school_id,
            community_id,
        ];

        // The default itinerary ratios.
        let default_itinerary_ratios = *self.get_global_property_value(SettingRatios).unwrap();

        let itinerary_ratios = std::array::from_fn(|i| {
            if setting_ids[i].is_some() {
                default_itinerary_ratios[i]
            } else {
                0.0
            }
        });

        let sum_ratio = itinerary_ratios.iter().copied().sum::<f64>();

        let normalized_itinerary_ratios = itinerary_ratios.map(|ratio| ratio / sum_ratio);

        self.set_property::<Person, Itinerary>(
            person_id,
            Itinerary {
                setting_ids,
                itinerary_ratios: normalized_itinerary_ratios,
            },
        );
        // Register setting membership for this person.
        let membership = self.get_data_mut(SettingMembershipPlugin);
        membership.add_members(&setting_ids, person_id);
    }

    fn add_person_to_single_setting(&mut self, person: PersonId, setting_id: SettingCode) {
        let data = self.get_data_mut(SettingMembershipPlugin);
        data.insert_active(setting_id, person);
    }

    fn remove_person_from_single_setting(&mut self, person_id: PersonId, setting_id: SettingCode) {
        let membership = self.get_data_mut(SettingMembershipPlugin);
        membership.remove_active(setting_id, person_id);
    }
    fn setup_itinerary_modifier<P: IndexableProperty<Person>, I: ItineraryModifier>(
        &mut self,
        person_property: P,
        modifier: I,
        change_setting_membership: SettingMembershipMethod,
    ) {
        // registeration needs to occur before setting membership changes are handled
        // so we have access to the modifier when handling setting membership changes
        self.register_itinerary_modifier(person_property, modifier);
        match change_setting_membership {
            SettingMembershipMethod::Static => {
                self.handle_setting_membership_removal(person_property);
            }
            SettingMembershipMethod::EventDriven => {
                // this method handles those that currently have the person property of
                // interest. Their itineraries will be impacted so we need to remove them.
                self.handle_setting_membership_removal(person_property);
                // this method handles those that have the person property of interest
                // set at some point in the future.
                self.add_and_store_event_subscription(person_property);
            }
            SettingMembershipMethod::None => {}
        }
    }

    fn remove_itinerary_modifier<P: IndexableProperty<Person>>(
        &mut self,
        person_property: P,
        change_setting_membership: SettingMembershipMethod,
    ) {
        // the setting addition needs to occur before removing the itinerary modifier
        // so we can still have access to the modifier associated with the itinerary to be removed
        if let SettingMembershipMethod::Static | SettingMembershipMethod::EventDriven =
            change_setting_membership
        {
            self.handle_setting_membership_addition(person_property);
        }

        if let SettingMembershipMethod::EventDriven = change_setting_membership {
            self.remove_event_subscription(person_property);
        }
        self.remove_itinerary_modifier_by_property(person_property);
    }

    fn handle_setting_membership_addition<P>(&mut self, person_property: P)
    where
        P: IndexableProperty<Person>,
    {
        let remaining_people: Vec<_> = self
            .query_result_iterator(with!(Person, person_property))
            .collect();
        for person_id in remaining_people {
            for setting_id in self.determine_setting_membership_addition(person_id, person_property)
            {
                self.add_person_to_single_setting(person_id, setting_id);
            }
        }
    }

    fn handle_setting_membership_removal<P>(&mut self, person_property: P)
    where
        P: IndexableProperty<Person>,
    {
        let remaining_people: Vec<_> = self
            .query_result_iterator(with!(Person, person_property))
            .collect();
        for person_id in remaining_people {
            for setting_id in self.determine_setting_membership_removal(person_id, person_property)
            {
                self.remove_person_from_single_setting(person_id, setting_id);
            }
        }
    }

    fn add_and_store_event_subscription<P>(&mut self, person_property: P)
    where
        P: IndexableProperty<Person>,
    {
        let listener_id =
            self.subscribe_to_event(move |context, event: PropertyChangeEvent<Person, P>| {
                if event.current == person_property {
                    let removals = context
                        .determine_setting_membership_removal(event.entity_id, person_property);
                    for setting_id in removals {
                        context.remove_person_from_single_setting(event.entity_id, setting_id);
                    }
                } else if event.previous == person_property {
                    let additions = context.determine_setting_membership_addition_event_driven(
                        event.entity_id,
                        person_property,
                    );
                    for setting_id in additions {
                        context.add_person_to_single_setting(event.entity_id, setting_id);
                    }
                }
            });
        self.get_data_mut(EventListenerPlugin)
            .add_event_listener_id(person_property, listener_id);
    }

    fn remove_event_subscription<P>(&mut self, person_property: P)
    where
        P: IndexableProperty<Person>,
    {
        let listener_ids = self
            .get_data_mut(EventListenerPlugin)
            .remove_event_listener_ids(person_property)
            .expect("Attempting to remove event subscription that is not stored in data plugin");
        for listener_id in listener_ids {
            self.unsubscribe_from_event(&listener_id);
        }
    }

    fn determine_setting_membership_addition<P>(
        &self,
        person_id: PersonId,
        person_property: P,
    ) -> Vec<SettingCode>
    where
        P: IndexableProperty<Person>,
    {
        // this needs to be their previous itinerary
        let setting_ids = self
            .get_property::<Person, Itinerary>(person_id)
            .setting_ids;
        let is_changed: fn(f64, f64) -> bool =
            |old: f64, modified: f64| modified > 0.0 && old == 0.0;
        let old = self.get_itinerary(person_id);
        let modified = self.get_itinerary_without_property(person_id, person_property);
        old.iter()
            .zip(modified.iter())
            .zip(setting_ids.iter())
            .filter_map(|((old, modified), setting_id)| {
                is_changed(*old, *modified).then_some(*setting_id).flatten()
            })
            .collect()
    }

    fn determine_setting_membership_addition_event_driven<P>(
        &self,
        person_id: PersonId,
        person_property: P,
    ) -> Vec<SettingCode>
    where
        P: IndexableProperty<Person>,
    {
        // this needs to be their previous itinerary
        let setting_ids = self
            .get_property::<Person, Itinerary>(person_id)
            .setting_ids;
        let is_changed: fn(f64, f64) -> bool =
            |old: f64, modified: f64| modified > 0.0 && old == 0.0;
        let old = self.get_itinerary_with_property(person_id, person_property);
        let modified = self.get_itinerary(person_id);
        old.iter()
            .zip(modified.iter())
            .zip(setting_ids.iter())
            .filter_map(|((old, modified), setting_id)| {
                is_changed(*old, *modified).then_some(*setting_id).flatten()
            })
            .collect()
    }

    fn determine_setting_membership_removal<P>(
        &self,
        person_id: PersonId,
        person_property: P,
    ) -> Vec<SettingCode>
    where
        P: IndexableProperty<Person>,
    {
        // this needs to be their previous itinerary
        let setting_ids = self
            .get_property::<Person, Itinerary>(person_id)
            .setting_ids;
        let is_changed: fn(f64, f64) -> bool =
            |old: f64, modified: f64| modified == 0.0 && old > 0.0;
        let old = self.get_itinerary_without_property(person_id, person_property);
        let modified = self.get_itinerary(person_id);
        old.iter()
            .zip(modified.iter())
            .zip(setting_ids.iter())
            .filter_map(|((old, modified), setting_id)| {
                is_changed(*old, *modified).then_some(*setting_id).flatten()
            })
            .collect()
    }
}
impl ContextSettingExt for Context {}

// Method used to check setting membership in other modules
pub fn is_an_active_member(
    context: &mut Context,
    person_id: PersonId,
    setting_id: SettingCode,
) -> bool {
    let data = context.get_data(SettingMembershipPlugin);
    let active_members = data.get_active_members(setting_id);
    active_members.is_some_and(|members| members.contains(&person_id))
}

pub fn init(context: &mut Context) -> Result<(), IxaError> {
    context.register_setting_global_properties();
    Ok(())
}

#[cfg(test)]
mod test {
    use super::*;
    use crate::itinerary_modifiers::create_itinerary_transition_matrix;
    use crate::population_loader::{Alive, CommunityId, HomeId, SchoolId, WorkId};
    use crate::{
        Age, Params,
        parameters::{GlobalParams, SettingProperties},
        pop_reader::{
            FIPSCode, PopulationReaderSettingCategory,
            parser::{parse_fips_home_id, parse_fips_school_id, parse_fips_workplace_id},
        },
    };
    use ixa::{HashMap, assert_almost_eq};

    fn make_home_id(home_id: &[u8]) -> SettingCode {
        SettingCode(parse_fips_home_id(home_id).unwrap().1)
    }

    fn make_school_id(school_id: &[u8]) -> SettingCode {
        SettingCode(parse_fips_school_id(school_id).unwrap().1)
    }

    fn make_workplace_id(workplace_id: &[u8]) -> SettingCode {
        SettingCode(parse_fips_workplace_id(workplace_id).unwrap().1)
    }

    fn make_community_id(home_id: &[u8]) -> SettingCode {
        let home_id = make_home_id(home_id).0;
        SettingCode(
            FIPSCode::with_category(
                home_id.state_code(),
                home_id.county_code(),
                home_id.census_tract_code(),
                PopulationReaderSettingCategory::CensusTract.encode(),
            )
            .unwrap(),
        )
    }

    fn setup_test_context(alpha: f64) -> Context {
        let mut context = Context::new();
        let parameters = Params {
            // We need to specify an itinerary split here even though we don't draw people from
            // itineraries because `load_synth_population` calls `create_itinerary` for each person,
            // and that function requires an itinerary write function to be set.
            settings_properties: HashMap::from_iter(
                [
                    (SettingCategory::Home, SettingProperties { alpha }),
                    (SettingCategory::School, SettingProperties { alpha }),
                    (SettingCategory::Work, SettingProperties { alpha }),
                    (SettingCategory::Community, SettingProperties { alpha }),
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
        init(&mut context).unwrap();
        context
    }

    fn assign_person_settings(
        context: &mut Context,
        person_id: PersonId,
        assignments: &[SettingCode],
        itinerary_ratios: [f64; SETTING_COUNT],
    ) {
        let mut setting_ids = [None; SETTING_COUNT];
        for setting_code in assignments {
            setting_ids[setting_code.category()] = Some(*setting_code);
        }
        context.set_property::<Person, Itinerary>(
            person_id,
            Itinerary {
                setting_ids,
                itinerary_ratios,
            },
        );
    }

    #[test]
    fn test_get_setting_size_empty() {
        let context = setup_test_context(0.0);
        let home_id = SettingCode::arbitrary_home_code();
        // No persons assigned yet
        let size = context.get_setting_size(home_id);
        assert_eq!(size, 0);
    }

    #[test]
    fn test_get_setting_size_multiple_categories() {
        let mut context = setup_test_context(0.0);
        let home_code = SettingCode::arbitrary_home_code();
        let community_code = home_code.extract_community();
        let work_code = SettingCode::arbitrary_workplace_code();

        let person1 = context.add_entity(with!(Person, Age(20))).unwrap();
        let person2 = context.add_entity(with!(Person, Age(21))).unwrap();
        let person3 = context.add_entity(with!(Person, Age(22))).unwrap();
        context.add_person_to_settings(person1, Some(home_code), None, None, Some(community_code));
        context.add_person_to_settings(person2, Some(home_code), None, None, Some(community_code));
        context.add_person_to_settings(person3, None, Some(work_code), None, None);

        let home_id = context.get_property::<Person, HomeId>(person1).0.unwrap();
        let work_id = context.get_property::<Person, WorkId>(person3).0.unwrap();
        let home_size = context.get_setting_size(home_id);
        let work_size = context.get_setting_size(work_id);
        assert_eq!(home_size, 2);
        assert_eq!(work_size, 1);
    }

    #[test]
    fn test_sample_person_from_home() {
        let mut context = setup_test_context(0.0);
        let person_id = context.add_entity(with!(Person, Age(20))).unwrap();
        context.add_person_to_settings(
            person_id,
            Some(make_home_id(b"160379602000011")),
            None,
            None,
            None,
        );
        let home_id = context.get_property::<Person, HomeId>(person_id).0.unwrap();
        let sampled = context.sample_person_from_setting(home_id).unwrap();
        assert_eq!(sampled, person_id);
    }

    #[test]
    fn test_sample_person_from_work() {
        let mut context = setup_test_context(0.0);
        let person_id = context.add_entity(with!(Person, Age(30))).unwrap();
        context.add_person_to_settings(
            person_id,
            None,
            Some(make_workplace_id(b"1603796020001332")),
            None,
            None,
        );
        let work_id = context.get_property::<Person, WorkId>(person_id).0.unwrap();
        let sampled = context.sample_person_from_setting(work_id).unwrap();
        assert_eq!(sampled, person_id);
    }

    #[test]
    fn test_sample_person_from_school() {
        let mut context = setup_test_context(0.0);
        let person_id = context.add_entity(with!(Person, Age(10))).unwrap();
        context.add_person_to_settings(
            person_id,
            None,
            None,
            Some(make_school_id(b"16037960200002")),
            None,
        );
        let school_id = context
            .get_property::<Person, SchoolId>(person_id)
            .0
            .unwrap();
        let sampled = context.sample_person_from_setting(school_id).unwrap();
        assert_eq!(sampled, person_id);
    }

    #[test]
    fn test_sample_person_from_community() {
        let mut context = setup_test_context(0.0);
        let person_id = context.add_entity(with!(Person, Age(40))).unwrap();
        context.add_person_to_settings(
            person_id,
            None,
            None,
            None,
            Some(make_community_id(b"160379602000011")),
        );
        let community_id = context
            .get_property::<Person, CommunityId>(person_id)
            .0
            .unwrap();
        let sampled = context.sample_person_from_setting(community_id).unwrap();
        assert_eq!(sampled, person_id);
    }

    #[test]
    fn test_get_setting_size() {
        let mut context = setup_test_context(0.0);
        let home_id = SettingCode::arbitrary_home_code();
        let person1 = context.add_entity(with!(Person, Age(20))).unwrap();
        let person2 = context.add_entity(with!(Person, Age(21))).unwrap();
        assign_person_settings(&mut context, person1, &[home_id], [1.0, 0.0, 0.0, 0.0]);
        assign_person_settings(&mut context, person2, &[home_id], [1.0, 0.0, 0.0, 0.0]);
        let size = context.get_setting_size(home_id);
        assert_eq!(size, 2);
    }

    #[test]
    #[should_panic(expected = "is not an active member of")]
    fn test_remove_from_wrong_setting_panics() {
        let mut context = setup_test_context(0.0);
        let home = SettingCode::arbitrary_home_code();
        let other_home = SettingCode::arbitrary_home_code();
        let community = home.extract_community();
        let people: Vec<PersonId> = (0..2)
            .map(|_| context.add_entity(with!(Person, Age(30))).unwrap())
            .collect();
        context.add_person_to_settings(people[0], Some(home), None, None, Some(community));
        context.add_person_to_settings(people[1], Some(other_home), None, None, Some(community));
        assert_eq!(context.get_setting_size(home), 1);

        // Settings the person was never in are ignored.
        context.remove_person_from_single_setting(people[0], SettingCode::arbitrary_home_code());
        assert_eq!(context.get_setting_size(home), 1);

        // A home the person is not in, but which has members, must not be touched.
        context.remove_person_from_single_setting(people[0], other_home);
    }

    #[test]
    fn test_membership_add_and_remove() {
        let mut context = setup_test_context(0.0);
        let home = SettingCode::arbitrary_home_code();
        let community = home.extract_community();
        let people: Vec<PersonId> = (0..4)
            .map(|_| context.add_entity(with!(Person, Age(30))).unwrap())
            .collect();
        for &person in &people[..2] {
            context.add_person_to_settings(person, Some(home), None, None, Some(community));
        }
        assert_eq!(context.get_setting_size(home), 2);

        for &person in &people[2..] {
            context.add_person_to_settings(person, Some(home), None, None, Some(community));
        }
        assert_eq!(
            context
                .get_data(SettingMembershipPlugin)
                .get_active_members(home),
            Some(&people)
        );

        context.remove_person_from_single_setting(people[0], home);
        context.remove_person_from_single_setting(people[2], home);
        assert_eq!(
            context
                .get_data(SettingMembershipPlugin)
                .get_active_members(home),
            Some(&vec![people[3], people[1]])
        );
        assert_eq!(context.get_all_setting_size_internal(home), 4);

        context.add_person_to_single_setting(people[0], home);
        context.add_person_to_single_setting(people[0], home);
        assert_eq!(context.get_setting_size(home), 3);
        assert_eq!(context.get_all_setting_size_internal(home), 4);
        assert_eq!(context.get_setting_size(community), 4);
    }

    #[test]
    fn test_get_setting_ratio() {
        let context = setup_test_context(0.0);
        let ratio = context.get_setting_ratio(SettingCategory::School).unwrap();
        assert_eq!(ratio, 0.25);
    }

    #[test]
    fn test_get_active_settings_for_person() {
        let mut context = setup_test_context(0.5);
        let home_id = SettingCode::arbitrary_home_code();
        let person_id = context.add_entity(with!(Person, Age(22))).unwrap();
        assign_person_settings(&mut context, person_id, &[home_id], [0.25, 0.0, 0.0, 0.0]);
        let active = context.get_settings_for_person(person_id).unwrap();
        assert_eq!(active.len(), 1);
        assert_eq!(active[0].0, home_id);
        assert_eq!(active[0].1, 0.25); // default ratio for home is 0.25
        assert_eq!(active[0].2, 0.0); // alpha is set to 0.5 size is set to 1 so the multipler is (1-1)^0.5 = 0
    }

    #[test]
    fn test_calculate_current_infectiousness_multiplier_for_person() {
        let alpha = 0.5;
        let mut context = setup_test_context(alpha);
        let home_id = SettingCode::arbitrary_home_code();
        let work_id = home_id.as_arbitrary_workplace_code();
        let p1 = context.add_entity(with!(Person, Age(23))).unwrap();
        let p2 = context.add_entity(with!(Person, Age(23))).unwrap();
        let p3 = context.add_entity(with!(Person, Age(23))).unwrap();
        assign_person_settings(&mut context, p1, &[home_id, work_id], [0.5, 0.5, 0.0, 0.0]);
        assign_person_settings(&mut context, p2, &[home_id, work_id], [0.5, 0.5, 0.0, 0.0]);
        assign_person_settings(&mut context, p3, &[home_id], [1.0, 0.0, 0.0, 0.0]);

        let val = context.calculate_current_infectiousness_multiplier_for_person(p1);
        // home size = 3, alpha = 0.5, so multiplier = (3-1)^0.5 = 2^0.5 = 1.41 * 0.5 = 0.707
        // work size = 2, alpha = 0.5, so multiplier = (2-1)^0.5 = 1^0.5 = 1 * 0.5 = 0.5
        assert_almost_eq!(val, 1.207, 0.001);
    }

    #[test]
    fn test_calculate_max_infectiousness_multiplier_for_person() {
        let alpha = 1.0;
        let mut context = setup_test_context(alpha);
        let home_id = SettingCode::arbitrary_home_code();
        let work_id = home_id.as_arbitrary_workplace_code();
        let p1 = context.add_entity(with!(Person, Age(24))).unwrap();
        let p2 = context.add_entity(with!(Person, Age(24))).unwrap();
        assign_person_settings(&mut context, p1, &[home_id, work_id], [0.5, 0.5, 0.0, 0.0]);
        assign_person_settings(&mut context, p2, &[home_id], [1.0, 0.0, 0.0, 0.0]);
        let val = context.calculate_max_infectiousness_multiplier_for_person(p1);
        // size = 2, alpha = 1.0, so multiplier = (2-1)^1 = 1
        assert_eq!(val, 1.0);
    }

    #[test]
    fn test_sample_person_from_setting() {
        let mut context = setup_test_context(0.0);
        let comm_id = SettingCode::arbitrary_home_code().extract_community();
        let person_id = context.add_entity(with!(Person, Age(25))).unwrap();
        assign_person_settings(&mut context, person_id, &[comm_id], [0.0, 0.0, 0.0, 1.0]);
        let sampled = context.sample_person_from_setting(comm_id).unwrap();
        assert_eq!(sampled, person_id);
    }

    #[test]
    fn test_sample_from_setting_with_exclusion() {
        let mut context = setup_test_context(0.0);
        let work_id = SettingCode::arbitrary_workplace_code();
        let p1 = context.add_entity(with!(Person, Age(26))).unwrap();
        let p2 = context.add_entity(with!(Person, Age(27))).unwrap();
        assign_person_settings(&mut context, p1, &[work_id], [0.0, 1.0, 0.0, 0.0]);
        assign_person_settings(&mut context, p2, &[work_id], [0.0, 1.0, 0.0, 0.0]);
        let sampled = context
            .sample_from_setting_with_exclusion(p1, work_id)
            .unwrap();
        assert_eq!(sampled, Some(p2));
    }

    #[test]
    fn test_sample_active_setting() {
        let mut context = setup_test_context(0.0);
        let home_id = SettingCode::arbitrary_home_code();
        let person_id = context.add_entity(with!(Person, Age(30))).unwrap();
        assign_person_settings(&mut context, person_id, &[home_id], [1.0, 0.0, 0.0, 0.0]);
        let sampled = context.sample_active_setting(person_id).unwrap();
        assert_eq!(sampled, home_id);
    }

    #[test]
    fn test_add_person_to_setting_and_add_index_setting() {
        let mut context = setup_test_context(0.0);
        let person_id = context.add_entity(with!(Person, Age(31))).unwrap();
        let setting_code = make_home_id(b"160379602000010");
        context.add_person_to_settings(person_id, Some(setting_code), None, None, None);
        let home_id = context.get_property::<Person, HomeId>(person_id).0.unwrap();
        let itinerary = context.get_property::<Person, Itinerary>(person_id);
        let setting_ids = itinerary.setting_ids;
        let itinerary_ratios = itinerary.itinerary_ratios;
        assert_eq!(setting_ids[SettingCategory::Home], Some(home_id));
        assert_eq!(itinerary_ratios[SettingCategory::Home], 1.0);
        assert_eq!(setting_ids[SettingCategory::Work], None);
        assert_eq!(setting_ids[SettingCategory::School], None);
        assert_eq!(setting_ids[SettingCategory::Community], None);
        assert_eq!(itinerary_ratios[SettingCategory::Work], 0.0);
        assert_eq!(itinerary_ratios[SettingCategory::School], 0.0);
        assert_eq!(itinerary_ratios[SettingCategory::Community], 0.0);
    }

    #[test]
    fn test_active_settings_with_itinerary_modifiers() {
        let mut context = setup_test_context(0.0);
        let person_id = context.add_entity(with!(Person, Age(20))).unwrap();
        context.add_person_to_settings(
            person_id,
            Some(make_home_id(b"160379602000011")),
            Some(make_workplace_id(b"1603796020001332")),
            Some(make_school_id(b"1603796020001443")),
            Some(make_community_id(b"160379602000011")),
        );
        let active_settings = context.get_settings_for_person(person_id).unwrap();
        let setting_codes: Vec<SettingCode> = active_settings.iter().map(|s| s.0).collect();
        let itinerary_ratios: Vec<f64> = active_settings.iter().map(|s| s.1).collect();
        let multipliers: Vec<f64> = active_settings.iter().map(|s| s.2).collect();

        let expected_setting_codes = vec![
            make_home_id(b"160379602000011"),
            make_workplace_id(b"1603796020001332"),
            make_school_id(b"1603796020001443"),
            make_community_id(b"160379602000011"),
        ];

        let expected_itinerary_ratios = vec![0.25, 0.25, 0.25, 0.25];

        let expected_multipliers = vec![1.0, 1.0, 1.0, 1.0]; // alpha is set to 0.0 so all multipliers are 1 regardless of size

        assert_eq!(setting_codes, expected_setting_codes);
        assert_eq!(itinerary_ratios, expected_itinerary_ratios);
        assert_eq!(multipliers, expected_multipliers);

        let weekend_matrix = [
            [0.0, 0.0, 0.0, 0.0],
            [0.5, 0.0, 0.0, 0.5],
            [0.5, 0.0, 0.0, 0.5],
            [0.0, 0.0, 0.0, 0.0],
        ];

        let weekend_modifier = create_itinerary_transition_matrix(Some(weekend_matrix), None, None);

        context.register_itinerary_modifier(Age(20), weekend_modifier);

        let active_settings = context.get_settings_for_person(person_id).unwrap();
        let setting_codes: Vec<SettingCode> = active_settings.iter().map(|s| s.0).collect();
        let itinerary_ratios: Vec<f64> = active_settings.iter().map(|s| s.1).collect();
        let multipliers: Vec<f64> = active_settings.iter().map(|s| s.2).collect();

        let expected_setting_codes = vec![
            make_home_id(b"160379602000011"),
            make_community_id(b"160379602000011"),
        ];
        let expected_itinerary_ratios = vec![0.5, 0.5];
        let expected_multipliers = vec![1.0, 1.0]; // alpha is set to 0.0 so all multipliers are 1 regardless of size

        assert_eq!(setting_codes, expected_setting_codes);
        assert_eq!(itinerary_ratios, expected_itinerary_ratios);
        assert_eq!(multipliers, expected_multipliers);
    }

    #[test]
    fn test_itinerary_modifier_prevalent_membership_rule() {
        let mut context = setup_test_context(0.0);
        let p1 = context.add_entity(with!(Person, Age(20))).unwrap();
        let home_id = make_home_id(b"160379602000011");
        let work_id = make_workplace_id(b"1603796020001332");
        let school_id = make_school_id(b"1603796020001443");
        let community_id = make_community_id(b"160379602000011");
        context.add_person_to_settings(
            p1,
            Some(home_id),
            Some(work_id),
            Some(school_id),
            Some(community_id),
        );

        let p2 = context.add_entity(with!(Person, Age(21))).unwrap();
        context.add_person_to_settings(
            p2,
            Some(home_id),
            Some(work_id),
            Some(school_id),
            Some(community_id),
        );

        let weekend_matrix = [
            [0.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.0],
        ];

        let weekend_modifier = create_itinerary_transition_matrix(Some(weekend_matrix), None, None);

        context.setup_itinerary_modifier(
            Age(20),
            weekend_modifier,
            SettingMembershipMethod::Static,
        );

        let active_settings = context.get_settings_for_person(p1).unwrap();
        assert_eq!(active_settings.len(), 2); // Only home and community should be active
        assert_eq!(context.get_setting_size(home_id), 2); // Both p1 and p2 are still members of home
        assert_eq!(context.get_setting_size(work_id), 1); // Only p2 is a member of work now
        assert_eq!(context.get_setting_size(school_id), 1); // Only p2 is a member of school now
        assert_eq!(context.get_setting_size(community_id), 2); // Both p1 and p2 are still members of community

        context.remove_itinerary_modifier(Age(20), SettingMembershipMethod::Static);

        let active_settings_after_removal = context.get_settings_for_person(p1).unwrap();
        assert_eq!(active_settings_after_removal.len(), 4); // All settings should be active again
        assert_eq!(context.get_setting_size(home_id), 2);
        assert_eq!(context.get_setting_size(work_id), 2);
        assert_eq!(context.get_setting_size(school_id), 2);
        assert_eq!(context.get_setting_size(community_id), 2);
    }

    #[test]
    fn test_add_and_remove_event_listener() {
        let mut context = Context::new();
        let listener_id = context.subscribe_to_event(
            move |_context, event: PropertyChangeEvent<Person, Alive>| {
                println!("Event received: {:?}", event.current);
            },
        );
        context
            .get_data_mut(EventListenerPlugin)
            .add_event_listener_id(Alive(true), listener_id);

        let optional_event_listener = context
            .get_data_mut(EventListenerPlugin)
            .get_event_listener_storage_mut::<Alive>();
        assert!(optional_event_listener.is_some());

        let event_map = &optional_event_listener.unwrap().event_listener_property_map;
        assert!(event_map.contains_key(&Alive(true)));
        assert_eq!(event_map.get(&Alive(true)).unwrap().len(), 1);
        assert!(!event_map.contains_key(&Alive(false)));

        context
            .get_data_mut(EventListenerPlugin)
            .remove_event_listener_ids(Alive(true));

        let optional_event_listener_after_removal = context
            .get_data_mut(EventListenerPlugin)
            .get_event_listener_storage_mut::<Alive>();
        let event_map_after_removal = &optional_event_listener_after_removal
            .unwrap()
            .event_listener_property_map;
        assert!(!event_map_after_removal.contains_key(&Alive(true)));
    }

    #[test]
    fn test_event_driven_membership() {
        let mut context = setup_test_context(0.0);
        let p1 = context.add_entity(with!(Person, Age(20))).unwrap();
        let home_id = make_home_id(b"160379602000011");
        let work_id = make_workplace_id(b"1603796020001332");
        let school_id = make_school_id(b"1603796020001443");
        let community_id = make_community_id(b"160379602000011");
        context.add_person_to_settings(
            p1,
            Some(home_id),
            Some(work_id),
            Some(school_id),
            Some(community_id),
        );

        let p2 = context.add_entity(with!(Person, Age(21))).unwrap();
        context.add_person_to_settings(
            p2,
            Some(home_id),
            Some(work_id),
            Some(school_id),
            Some(community_id),
        );

        let weekend_matrix = [
            [0.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.0],
        ];

        let weekend_modifier = create_itinerary_transition_matrix(Some(weekend_matrix), None, None);

        context.setup_itinerary_modifier(
            Alive(false),
            weekend_modifier,
            SettingMembershipMethod::EventDriven,
        );

        let active_settings = context.get_settings_for_person(p1).unwrap();
        assert_eq!(active_settings.len(), 4); // All settings should be active initially
        assert_eq!(context.get_setting_size(home_id), 2); // Both p1 and p2 are still members of home
        assert_eq!(context.get_setting_size(work_id), 2); //  Both p1 and p2 are members of work now
        assert_eq!(context.get_setting_size(school_id), 2); // Both p1 and p2 are members of school now
        assert_eq!(context.get_setting_size(community_id), 2); // Both p1 and p2 are still members of community

        context.add_plan(1.0, move |context| {
            context.set_property(p1, Alive(false));
        });
        context.add_plan(1.0, move |context| {
            let active_settings = context.get_settings_for_person(p1).unwrap();
            assert_eq!(active_settings.len(), 2); // Only home and community should be active
            assert_eq!(context.get_setting_size(home_id), 2); // Both p1 and p2 are still members of home
            assert_eq!(context.get_setting_size(work_id), 1); // Only p2 is a member of work now
            assert_eq!(context.get_setting_size(school_id), 1); // Only p2 is a member of school now
            assert_eq!(context.get_setting_size(community_id), 2); // Both p1 and p2 are still members of community
        });

        context.add_plan(2.0, move |context| {
            context.set_property(p1, Alive(true));
        });
        context.add_plan(2.0, move |context| {
            let active_settings = context.get_settings_for_person(p1).unwrap();
            assert_eq!(active_settings.len(), 4); // All settings should be active again
            assert_eq!(context.get_setting_size(home_id), 2); // Both p1 and p2 are still members of home
            assert_eq!(context.get_setting_size(work_id), 2); //  Both p1 and p2 are members of work now
            assert_eq!(context.get_setting_size(school_id), 2); // Both p1 and p2 are members of school now
            assert_eq!(context.get_setting_size(community_id), 2); // Both p1 and p2 are still members of community
        });
        context.execute();
    }

    #[test]
    fn test_event_driven_membership_with_property_removal() {
        let mut context = setup_test_context(0.0);
        let p1 = context.add_entity(with!(Person, Age(20))).unwrap();
        let home_id = make_home_id(b"160379602000011");
        let work_id = make_workplace_id(b"1603796020001332");
        let school_id = make_school_id(b"1603796020001443");
        let community_id = make_community_id(b"160379602000011");
        context.add_person_to_settings(
            p1,
            Some(home_id),
            Some(work_id),
            Some(school_id),
            Some(community_id),
        );

        let p2 = context.add_entity(with!(Person, Age(21))).unwrap();
        context.add_person_to_settings(
            p2,
            Some(home_id),
            Some(work_id),
            Some(school_id),
            Some(community_id),
        );

        let weekend_matrix = [
            [0.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.0],
        ];

        let weekend_modifier = create_itinerary_transition_matrix(Some(weekend_matrix), None, None);

        context.setup_itinerary_modifier(
            Alive(false),
            weekend_modifier,
            SettingMembershipMethod::EventDriven,
        );

        let active_settings = context.get_settings_for_person(p1).unwrap();
        assert_eq!(active_settings.len(), 4); // All settings should be active initially
        assert_eq!(context.get_setting_size(home_id), 2); // Both p1 and p2 are still members of home
        assert_eq!(context.get_setting_size(work_id), 2); //  Both p1 and p2 are members of work now
        assert_eq!(context.get_setting_size(school_id), 2); // Both p1 and p2 are members of school now
        assert_eq!(context.get_setting_size(community_id), 2); // Both p1 and p2 are still members of community

        context.add_plan(1.0, move |context| {
            context.set_property(p1, Alive(false));
        });
        context.add_plan(1.0, move |context| {
            let active_settings = context.get_settings_for_person(p1).unwrap();
            assert_eq!(active_settings.len(), 2); // Only home and community should be active
            assert_eq!(context.get_setting_size(home_id), 2); // Both p1 and p2 are still members of home
            assert_eq!(context.get_setting_size(work_id), 1); // Only p2 is a member of work now
            assert_eq!(context.get_setting_size(school_id), 1); // Only p2 is a member of school now
            assert_eq!(context.get_setting_size(community_id), 2); // Both p1 and p2 are still members of community
        });

        context.add_plan(2.0, move |context| {
            context.remove_itinerary_modifier(Alive(false), SettingMembershipMethod::EventDriven);
        });
        context.add_plan(2.0, move |context| {
            let active_settings = context.get_settings_for_person(p1).unwrap();
            assert_eq!(active_settings.len(), 4); // All settings should be active again
            assert_eq!(context.get_setting_size(home_id), 2); // Both p1 and p2 are still members of home
            assert_eq!(context.get_setting_size(work_id), 2); //  Both p1 and p2 are members of work now
            assert_eq!(context.get_setting_size(school_id), 2); // Both p1 and p2 are members of school now
            assert_eq!(context.get_setting_size(community_id), 2); // Both p1 and p2 are still members of community
        });
        context.execute();
    }

    #[test]
    fn test_event_driven_membership_with_property_before_registration() {
        let mut context = setup_test_context(0.0);
        let p1 = context
            .add_entity(with!(Person, Age(20), Alive(false)))
            .unwrap();
        let home_id = make_home_id(b"160379602000011");
        let work_id = make_workplace_id(b"1603796020001332");
        let school_id = make_school_id(b"1603796020001443");
        let community_id = make_community_id(b"160379602000011");
        context.add_person_to_settings(
            p1,
            Some(home_id),
            Some(work_id),
            Some(school_id),
            Some(community_id),
        );

        let p2 = context.add_entity(with!(Person, Age(21))).unwrap();
        context.add_person_to_settings(
            p2,
            Some(home_id),
            Some(work_id),
            Some(school_id),
            Some(community_id),
        );

        let weekend_matrix = [
            [0.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.0],
        ];

        let weekend_modifier = create_itinerary_transition_matrix(Some(weekend_matrix), None, None);

        context.setup_itinerary_modifier(
            Alive(false),
            weekend_modifier,
            SettingMembershipMethod::EventDriven,
        );

        let active_settings = context.get_settings_for_person(p1).unwrap();
        assert_eq!(active_settings.len(), 2); // Two settings should be active initially
        assert_eq!(context.get_setting_size(home_id), 2); // Both p1 and p2 are still members of home
        assert_eq!(context.get_setting_size(work_id), 1); //  Only p2 is a member of work now
        assert_eq!(context.get_setting_size(school_id), 1); // Only p2 is a member of school now
        assert_eq!(context.get_setting_size(community_id), 2); // Both p1 and p2 are still members of community

        context.add_plan(1.0, move |context| {
            context.set_property(p1, Alive(true));
        });
        context.add_plan(1.0, move |context| {
            let active_settings = context.get_settings_for_person(p1).unwrap();
            assert_eq!(active_settings.len(), 4); // All four settings should be active
            assert_eq!(context.get_setting_size(home_id), 2); // Both p1 and p2 are still members of home
            assert_eq!(context.get_setting_size(work_id), 2); // Both p1 and p2 are members of work now
            assert_eq!(context.get_setting_size(school_id), 2); // Both p1 and p2 are members of school now
            assert_eq!(context.get_setting_size(community_id), 2); // Both p1 and p2 are still members of community
        });

        context.add_plan(2.0, move |context| {
            context.remove_itinerary_modifier(Alive(false), SettingMembershipMethod::EventDriven);
        });
        context.add_plan(2.0, move |context| {
            let active_settings = context.get_settings_for_person(p1).unwrap();
            assert_eq!(active_settings.len(), 4); // All settings should be active again
            assert_eq!(context.get_setting_size(home_id), 2); // Both p1 and p2 are still members of home
            assert_eq!(context.get_setting_size(work_id), 2); //  Both p1 and p2 are members of work now
            assert_eq!(context.get_setting_size(school_id), 2); // Both p1 and p2 are members of school now
            assert_eq!(context.get_setting_size(community_id), 2); // Both p1 and p2 are still members of community
        });
        context.execute();
    }

    #[test]
    fn test_no_membership_change_after_event_subscription_deletion() {
        let mut context = setup_test_context(0.0);
        let p1 = context.add_entity(with!(Person, Age(20))).unwrap();
        let home_id = make_home_id(b"160379602000011");
        let work_id = make_workplace_id(b"1603796020001332");
        let school_id = make_school_id(b"1603796020001443");
        let community_id = make_community_id(b"160379602000011");
        context.add_person_to_settings(
            p1,
            Some(home_id),
            Some(work_id),
            Some(school_id),
            Some(community_id),
        );

        let weekend_matrix = [
            [0.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [1.0, 0.0, 0.0, 0.0],
            [0.0, 0.0, 0.0, 0.0],
        ];

        let weekend_modifier = create_itinerary_transition_matrix(Some(weekend_matrix), None, None);

        context.setup_itinerary_modifier(
            Alive(false),
            weekend_modifier,
            SettingMembershipMethod::EventDriven,
        );

        let active_settings = context.get_settings_for_person(p1).unwrap();
        assert_eq!(active_settings.len(), 4); // All four settings should  should be active
        assert_eq!(context.get_setting_size(home_id), 1);
        assert_eq!(context.get_setting_size(work_id), 1);
        assert_eq!(context.get_setting_size(school_id), 1);
        assert_eq!(context.get_setting_size(community_id), 1);

        context.add_plan(1.0, move |context| {
            context.set_property(p1, Alive(false));
        });
        context.add_plan(1.0, move |context| {
            let active_settings = context.get_settings_for_person(p1).unwrap();
            assert_eq!(active_settings.len(), 2); // Only two settings should be active
            assert_eq!(context.get_setting_size(home_id), 1); // They stay in home
            assert_eq!(context.get_setting_size(work_id), 0); //  They are removed from work now
            assert_eq!(context.get_setting_size(school_id), 0); // They are removed from school now
            assert_eq!(context.get_setting_size(community_id), 1); // They stay in community
        });
        context.add_plan(1.0, move |context| {
            context.set_property(p1, Alive(true));
        });

        context.add_plan(2.0, move |context| {
            context.remove_itinerary_modifier(Alive(false), SettingMembershipMethod::EventDriven);
        });
        context.add_plan(2.0, move |context| {
            context.set_property(p1, Alive(false));
        });
        context.add_plan(2.0, move |context| {
            let active_settings = context.get_settings_for_person(p1).unwrap();
            assert_eq!(active_settings.len(), 4); // All settings should be active again
            assert_eq!(context.get_setting_size(home_id), 1);
            assert_eq!(context.get_setting_size(work_id), 1);
            assert_eq!(context.get_setting_size(school_id), 1);
            assert_eq!(context.get_setting_size(community_id), 1);
        });
        context.execute();
    }

    #[test]
    #[should_panic(
        expected = "Attempting to remove event subscription that is not stored in data plugin"
    )]
    fn test_listener_remove_twice_error() {
        let mut context = Context::new();
        context.add_and_store_event_subscription(Alive(true));
        context.remove_event_subscription(Alive(true));
        context.remove_event_subscription(Alive(true));
    }
}
