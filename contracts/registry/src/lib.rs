#![no_std]
//! Levykeep registry: which estates exist, who runs them, who owns each unit.

use levykeep_interfaces::{Estate, Unit, FULL_WEIGHT, TTL_EXTEND_TO, TTL_THRESHOLD};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, Address, Env, String,
};

#[cfg(test)]
mod test;

/// Longest accepted estate name or unit label, in bytes.
pub const MAX_TEXT_LEN: u32 = 64;
/// Largest weight a unit can have: a hundred times the standard charge.
pub const MAX_WEIGHT: u32 = 100 * FULL_WEIGHT;
/// Waiting period for a recovery when the deployment does not set one.
const DEFAULT_RECOVERY_SECS: u64 = 30 * 24 * 60 * 60;

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    /// No estate has this id.
    EstateNotFound = 1,
    /// The estate has no unit with this id.
    UnitNotFound = 2,
    /// The chair and the manager must be different accounts.
    ChairIsManager = 3,
    /// The estate is sealed, so its units are fixed.
    EstateSealed = 4,
    /// An estate needs at least one unit before it is sealed.
    NoUnits = 5,
    /// A name or label is empty or longer than `MAX_TEXT_LEN` bytes.
    InvalidText = 6,
    /// A counter reached its largest value.
    Overflow = 7,
    /// Owners can elect a chair only after the estate is sealed.
    EstateNotSealed = 8,
    /// The candidate is already the chair.
    AlreadyChair = 9,
    /// The account already owns the unit.
    AlreadyOwner = 10,
    /// The estate already has a recovery under way.
    RecoveryPending = 11,
    /// The estate has no recovery under way.
    NoRecovery = 12,
    /// The waiting period is not over yet.
    RecoveryTooEarly = 13,
    /// Only the unit's owner or the chair can stop a recovery.
    CannotStopRecovery = 14,
    /// A weight must be between 1 and `MAX_WEIGHT` basis points.
    InvalidWeight = 15,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    NextEstate,
    Estate(u64),
    Unit(u64, u32),
    /// Election number for an estate. Goes up each time the chair changes.
    Term(u64),
    /// The candidate a unit backs: estate, term, unit.
    Ballot(u64, u32, u32),
    /// Units backing a candidate: estate, term, candidate.
    Backing(u64, u32, Address),
    RecoverySecs,
    /// The recovery under way in an estate.
    Recovery(u64),
}

/// A request to move a unit whose owner has lost their key.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Recovery {
    pub unit_id: u32,
    pub new_owner: Address,
    /// The new owner can complete the recovery from this time on.
    pub ready_at: u64,
}

#[contractevent]
pub struct EstateCreated {
    #[topic]
    pub estate_id: u64,
    pub name: String,
    pub chair: Address,
    pub manager: Address,
}

#[contractevent]
pub struct UnitAdded {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub unit_id: u32,
    pub label: String,
    pub owner: Address,
}

#[contractevent]
pub struct WeightSet {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub unit_id: u32,
    pub weight: u32,
}

#[contractevent]
pub struct UnitsSealed {
    #[topic]
    pub estate_id: u64,
    pub unit_count: u32,
}

#[contractevent]
pub struct UnitTransferred {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub unit_id: u32,
    pub from: Address,
    pub to: Address,
}

#[contractevent]
pub struct RecoveryRequested {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub unit_id: u32,
    pub new_owner: Address,
    pub ready_at: u64,
}

#[contractevent]
pub struct RecoveryStopped {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub unit_id: u32,
    pub by: Address,
}

#[contractevent]
pub struct UnitRecovered {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub unit_id: u32,
    pub from: Address,
    pub to: Address,
}

#[contractevent]
pub struct ManagerChanged {
    #[topic]
    pub estate_id: u64,
    pub old_manager: Address,
    pub new_manager: Address,
}

#[contractevent]
pub struct ChairVoteCast {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub unit_id: u32,
    pub candidate: Address,
}

#[contractevent]
pub struct ChairChanged {
    #[topic]
    pub estate_id: u64,
    pub old_chair: Address,
    pub new_chair: Address,
}

#[contract]
pub struct Registry;

#[contractimpl]
impl Registry {
    /// `recovery_secs` is how long an owner has to stop a recovery.
    pub fn __constructor(env: Env, recovery_secs: u64) {
        let storage = env.storage().instance();
        storage.set(&DataKey::RecoverySecs, &recovery_secs);
        storage.extend_ttl(TTL_THRESHOLD, TTL_EXTEND_TO);
    }

    /// Creates an estate and returns its id. Ids start at 1.
    pub fn create_estate(
        env: Env,
        chair: Address,
        manager: Address,
        name: String,
    ) -> Result<u64, Error> {
        chair.require_auth();
        if chair == manager {
            return Err(Error::ChairIsManager);
        }
        check_text(&name)?;

        let storage = env.storage().instance();
        let id: u64 = storage.get(&DataKey::NextEstate).unwrap_or(1);
        let next = id.checked_add(1).ok_or(Error::Overflow)?;
        storage.set(&DataKey::NextEstate, &next);
        storage.extend_ttl(TTL_THRESHOLD, TTL_EXTEND_TO);

        let estate = Estate {
            name: name.clone(),
            chair: chair.clone(),
            manager: manager.clone(),
            unit_count: 0,
            sealed: false,
        };
        save(&env, &DataKey::Estate(id), &estate);
        EstateCreated {
            estate_id: id,
            name,
            chair,
            manager,
        }
        .publish(&env);
        Ok(id)
    }

    /// Adds a unit before the estate is sealed. Unit ids start at 1. The unit pays
    /// the standard charge unless `set_weight` changes that.
    pub fn add_unit(env: Env, estate_id: u64, label: String, owner: Address) -> Result<u32, Error> {
        let mut estate = load_estate(&env, estate_id)?;
        estate.chair.require_auth();
        if estate.sealed {
            return Err(Error::EstateSealed);
        }
        check_text(&label)?;

        let unit_id = estate.unit_count.checked_add(1).ok_or(Error::Overflow)?;
        estate.unit_count = unit_id;
        save(&env, &DataKey::Estate(estate_id), &estate);
        let unit = Unit {
            label: label.clone(),
            owner: owner.clone(),
            weight: FULL_WEIGHT,
        };
        save(&env, &DataKey::Unit(estate_id, unit_id), &unit);
        UnitAdded {
            estate_id,
            unit_id,
            label,
            owner,
        }
        .publish(&env);
        Ok(unit_id)
    }

    /// Sets how much of the standard charge a unit pays, in basis points, for
    /// example by floor area. Fixed once the estate is sealed, so nobody can be
    /// singled out later. Weights do not affect votes.
    pub fn set_weight(env: Env, estate_id: u64, unit_id: u32, weight: u32) -> Result<(), Error> {
        let estate = load_estate(&env, estate_id)?;
        estate.chair.require_auth();
        if estate.sealed {
            return Err(Error::EstateSealed);
        }
        if weight == 0 || weight > MAX_WEIGHT {
            return Err(Error::InvalidWeight);
        }
        let mut unit = load_unit(&env, estate_id, unit_id)?;
        unit.weight = weight;
        save(&env, &DataKey::Unit(estate_id, unit_id), &unit);
        WeightSet {
            estate_id,
            unit_id,
            weight,
        }
        .publish(&env);
        Ok(())
    }

    /// Fixes the units and their weights for good. Votes need a sealed estate, so the
    /// chair cannot add units later to swing a result.
    pub fn seal_units(env: Env, estate_id: u64) -> Result<(), Error> {
        let mut estate = load_estate(&env, estate_id)?;
        estate.chair.require_auth();
        if estate.sealed {
            return Err(Error::EstateSealed);
        }
        if estate.unit_count == 0 {
            return Err(Error::NoUnits);
        }
        estate.sealed = true;
        save(&env, &DataKey::Estate(estate_id), &estate);
        UnitsSealed {
            estate_id,
            unit_count: estate.unit_count,
        }
        .publish(&env);
        Ok(())
    }

    /// Hands a unit to a new owner. Only the current owner can do this. It stops
    /// a recovery of the unit, because the owner's key clearly works.
    pub fn transfer_unit(
        env: Env,
        estate_id: u64,
        unit_id: u32,
        new_owner: Address,
    ) -> Result<(), Error> {
        let mut unit = load_unit(&env, estate_id, unit_id)?;
        unit.owner.require_auth();
        let from = unit.owner;
        if load_recovery(&env, estate_id).is_some_and(|r| r.unit_id == unit_id) {
            end_recovery(&env, estate_id, unit_id, from.clone());
        }
        unit.owner = new_owner.clone();
        save(&env, &DataKey::Unit(estate_id, unit_id), &unit);
        UnitTransferred {
            estate_id,
            unit_id,
            from,
            to: new_owner,
        }
        .publish(&env);
        Ok(())
    }

    /// Asks to move a unit whose owner has lost their key. Only the chair can do
    /// this, and nothing moves until the waiting period is over and the new owner
    /// signs.
    ///
    /// An estate has one recovery at a time, so a dishonest chair cannot take
    /// over many units at once.
    pub fn request_recovery(
        env: Env,
        estate_id: u64,
        unit_id: u32,
        new_owner: Address,
    ) -> Result<(), Error> {
        load_estate(&env, estate_id)?.chair.require_auth();
        if load_unit(&env, estate_id, unit_id)?.owner == new_owner {
            return Err(Error::AlreadyOwner);
        }
        if load_recovery(&env, estate_id).is_some() {
            return Err(Error::RecoveryPending);
        }
        let ready_at = env
            .ledger()
            .timestamp()
            .checked_add(Self::recovery_secs(env.clone()))
            .ok_or(Error::Overflow)?;
        let recovery = Recovery {
            unit_id,
            new_owner: new_owner.clone(),
            ready_at,
        };
        save(&env, &DataKey::Recovery(estate_id), &recovery);
        RecoveryRequested {
            estate_id,
            unit_id,
            new_owner,
            ready_at,
        }
        .publish(&env);
        Ok(())
    }

    /// Stops the recovery under way. The unit's owner can do this at any time
    /// before it completes, and so can the chair.
    pub fn stop_recovery(env: Env, estate_id: u64, caller: Address) -> Result<(), Error> {
        caller.require_auth();
        let recovery = load_recovery(&env, estate_id).ok_or(Error::NoRecovery)?;
        let unit = load_unit(&env, estate_id, recovery.unit_id)?;
        if caller != unit.owner && caller != load_estate(&env, estate_id)?.chair {
            return Err(Error::CannotStopRecovery);
        }
        end_recovery(&env, estate_id, recovery.unit_id, caller);
        Ok(())
    }

    /// Moves the unit once the waiting period is over. The new owner signs, which
    /// proves that the new key works.
    pub fn complete_recovery(env: Env, estate_id: u64) -> Result<(), Error> {
        let recovery = load_recovery(&env, estate_id).ok_or(Error::NoRecovery)?;
        recovery.new_owner.require_auth();
        if env.ledger().timestamp() < recovery.ready_at {
            return Err(Error::RecoveryTooEarly);
        }
        let unit_id = recovery.unit_id;
        let mut unit = load_unit(&env, estate_id, unit_id)?;
        let from = unit.owner;
        unit.owner = recovery.new_owner.clone();
        save(&env, &DataKey::Unit(estate_id, unit_id), &unit);
        env.storage()
            .persistent()
            .remove(&DataKey::Recovery(estate_id));
        UnitRecovered {
            estate_id,
            unit_id,
            from,
            to: recovery.new_owner,
        }
        .publish(&env);
        Ok(())
    }

    /// The recovery under way in an estate, if any.
    pub fn recovery_of(env: Env, estate_id: u64) -> Option<Recovery> {
        load_recovery(&env, estate_id)
    }

    pub fn recovery_secs(env: Env) -> u64 {
        env.storage()
            .instance()
            .get(&DataKey::RecoverySecs)
            .unwrap_or(DEFAULT_RECOVERY_SECS)
    }

    /// Replaces the manager. Only the chair can do this.
    pub fn set_manager(env: Env, estate_id: u64, new_manager: Address) -> Result<(), Error> {
        let mut estate = load_estate(&env, estate_id)?;
        estate.chair.require_auth();
        if estate.chair == new_manager {
            return Err(Error::ChairIsManager);
        }
        let old_manager = estate.manager;
        estate.manager = new_manager.clone();
        save(&env, &DataKey::Estate(estate_id), &estate);
        ManagerChanged {
            estate_id,
            old_manager,
            new_manager,
        }
        .publish(&env);
        Ok(())
    }

    /// Backs a candidate for chair. The candidate takes over as soon as more than
    /// half of all units back them. The sitting chair has no say, so owners can
    /// replace a chair who has left or lost their key.
    ///
    /// A unit backs one candidate at a time and can switch until the chair
    /// changes. Every ballot is then void and a new term starts.
    pub fn vote_chair(
        env: Env,
        estate_id: u64,
        unit_id: u32,
        candidate: Address,
    ) -> Result<(), Error> {
        let mut estate = load_estate(&env, estate_id)?;
        load_unit(&env, estate_id, unit_id)?.owner.require_auth();
        if !estate.sealed {
            return Err(Error::EstateNotSealed);
        }
        if candidate == estate.manager {
            return Err(Error::ChairIsManager);
        }
        if candidate == estate.chair {
            return Err(Error::AlreadyChair);
        }

        let term = load_term(&env, estate_id);
        let ballot = DataKey::Ballot(estate_id, term, unit_id);
        let previous: Option<Address> = env.storage().persistent().get(&ballot);
        if let Some(previous) = previous {
            let units = load_backing(&env, estate_id, term, &previous);
            save(
                &env,
                &DataKey::Backing(estate_id, term, previous),
                &(units - 1),
            );
        }
        save(&env, &ballot, &candidate);
        let backing = load_backing(&env, estate_id, term, &candidate) + 1;
        save(
            &env,
            &DataKey::Backing(estate_id, term, candidate.clone()),
            &backing,
        );
        ChairVoteCast {
            estate_id,
            unit_id,
            candidate: candidate.clone(),
        }
        .publish(&env);

        if u64::from(backing) * 2 > u64::from(estate.unit_count) {
            let old_chair = estate.chair;
            estate.chair = candidate.clone();
            save(&env, &DataKey::Estate(estate_id), &estate);
            let next = term.checked_add(1).ok_or(Error::Overflow)?;
            save(&env, &DataKey::Term(estate_id), &next);
            ChairChanged {
                estate_id,
                old_chair,
                new_chair: candidate,
            }
            .publish(&env);
        }
        Ok(())
    }

    /// The candidate a unit backs in the current term, if any.
    pub fn chair_vote_of(env: Env, estate_id: u64, unit_id: u32) -> Option<Address> {
        let term = load_term(&env, estate_id);
        env.storage()
            .persistent()
            .get(&DataKey::Ballot(estate_id, term, unit_id))
    }

    pub fn estate(env: Env, estate_id: u64) -> Result<Estate, Error> {
        load_estate(&env, estate_id)
    }

    pub fn unit(env: Env, estate_id: u64, unit_id: u32) -> Result<Unit, Error> {
        load_unit(&env, estate_id, unit_id)
    }

    /// Number of estates created so far.
    pub fn estate_count(env: Env) -> u64 {
        let next: u64 = env
            .storage()
            .instance()
            .get(&DataKey::NextEstate)
            .unwrap_or(1);
        next - 1
    }
}

fn check_text(text: &String) -> Result<(), Error> {
    if text.is_empty() || text.len() > MAX_TEXT_LEN {
        return Err(Error::InvalidText);
    }
    Ok(())
}

fn save<V: soroban_sdk::IntoVal<Env, soroban_sdk::Val>>(env: &Env, key: &DataKey, value: &V) {
    let storage = env.storage().persistent();
    storage.set(key, value);
    storage.extend_ttl(key, TTL_THRESHOLD, TTL_EXTEND_TO);
}

fn load_recovery(env: &Env, estate_id: u64) -> Option<Recovery> {
    env.storage()
        .persistent()
        .get(&DataKey::Recovery(estate_id))
}

fn end_recovery(env: &Env, estate_id: u64, unit_id: u32, by: Address) {
    env.storage()
        .persistent()
        .remove(&DataKey::Recovery(estate_id));
    RecoveryStopped {
        estate_id,
        unit_id,
        by,
    }
    .publish(env);
}

fn load_term(env: &Env, estate_id: u64) -> u32 {
    env.storage()
        .persistent()
        .get(&DataKey::Term(estate_id))
        .unwrap_or(0)
}

fn load_backing(env: &Env, estate_id: u64, term: u32, candidate: &Address) -> u32 {
    env.storage()
        .persistent()
        .get(&DataKey::Backing(estate_id, term, candidate.clone()))
        .unwrap_or(0)
}

fn load_estate(env: &Env, estate_id: u64) -> Result<Estate, Error> {
    let key = DataKey::Estate(estate_id);
    let storage = env.storage().persistent();
    let estate = storage.get(&key).ok_or(Error::EstateNotFound)?;
    storage.extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND_TO);
    Ok(estate)
}

fn load_unit(env: &Env, estate_id: u64, unit_id: u32) -> Result<Unit, Error> {
    let key = DataKey::Unit(estate_id, unit_id);
    let storage = env.storage().persistent();
    let unit = storage.get(&key).ok_or(Error::UnitNotFound)?;
    storage.extend_ttl(&key, TTL_THRESHOLD, TTL_EXTEND_TO);
    Ok(unit)
}
