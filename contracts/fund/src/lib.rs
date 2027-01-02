#![no_std]
//! Levykeep fund: collects levies and keeps the reserve apart from running costs.
//!
//! The manager can spend the operating balance. Nobody can spend the reserve
//! directly: it only leaves through `release_reserve`, which accepts calls from
//! the works contract alone.

use levykeep_interfaces::{Estate, Fund, RegistryClient, TTL_EXTEND_TO, TTL_THRESHOLD};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, token, Address, BytesN, Env,
};

#[cfg(test)]
mod test;
#[cfg(test)]
mod test_properties;

/// Basis points in a whole.
pub const BPS: i128 = 10_000;

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    /// The estate has not opened a fund.
    FundNotFound = 1,
    /// The estate already has a fund.
    FundExists = 2,
    /// The estate must be sealed before its fund opens.
    EstateNotSealed = 3,
    /// The share is zero, above 100%, or not higher than the current share.
    InvalidReserveShare = 4,
    /// The amount must be above zero.
    InvalidAmount = 5,
    /// The billing period must be longer than zero seconds.
    InvalidPeriod = 6,
    /// The operating balance is smaller than the amount.
    InsufficientOperating = 7,
    /// The reserve is smaller than the amount.
    InsufficientReserve = 8,
    /// The works contract is already linked and cannot change.
    WorksAlreadySet = 9,
    /// No works contract is linked yet.
    WorksNotSet = 10,
    /// The result does not fit in the number type.
    Overflow = 11,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Admin,
    Registry,
    Works,
    Fund(u64),
    Levy(u64),
    Paid(u64, u32),
}

/// The standard charge per period. Each unit owes its weight's share of it.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Levy {
    pub amount: i128,
    pub period: u64,
    /// When `amount` first falls due. It falls due again every `period` seconds.
    pub start: u64,
    /// What a unit with full weight was charged under earlier levies.
    pub accrued: i128,
}

#[contractevent]
pub struct FundOpened {
    #[topic]
    pub estate_id: u64,
    pub token: Address,
    pub reserve_bps: u32,
}

#[contractevent]
pub struct ReserveShareRaised {
    #[topic]
    pub estate_id: u64,
    pub reserve_bps: u32,
}

#[contractevent]
pub struct LevySet {
    #[topic]
    pub estate_id: u64,
    pub amount: i128,
    pub period: u64,
    pub start: u64,
}

#[contractevent]
pub struct LevyPaid {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub unit_id: u32,
    pub payer: Address,
    pub to_operating: i128,
    pub to_reserve: i128,
}

#[contractevent]
pub struct OperatingSpent {
    #[topic]
    pub estate_id: u64,
    pub to: Address,
    pub amount: i128,
    /// SHA-256 of the invoice or receipt.
    pub document_hash: BytesN<32>,
}

#[contractevent]
pub struct ReserveReleased {
    #[topic]
    pub estate_id: u64,
    pub to: Address,
    pub amount: i128,
}

#[contract]
pub struct FundContract;

#[contractimpl]
impl FundContract {
    pub fn __constructor(env: Env, admin: Address, registry: Address) {
        let storage = env.storage().instance();
        storage.set(&DataKey::Admin, &admin);
        storage.set(&DataKey::Registry, &registry);
        storage.extend_ttl(TTL_THRESHOLD, TTL_EXTEND_TO);
    }

    /// Links the works contract. Works once; after that the admin has no powers.
    pub fn set_works(env: Env, works: Address) -> Result<(), Error> {
        let storage = env.storage().instance();
        if storage.has(&DataKey::Works) {
            return Err(Error::WorksAlreadySet);
        }
        instance_address(&env, &DataKey::Admin).require_auth();
        storage.set(&DataKey::Works, &works);
        Ok(())
    }

    /// Opens the fund for a sealed estate. The token cannot be changed later.
    pub fn open_fund(
        env: Env,
        estate_id: u64,
        token: Address,
        reserve_bps: u32,
    ) -> Result<(), Error> {
        let estate = estate(&env, estate_id);
        estate.chair.require_auth();
        if !estate.sealed {
            return Err(Error::EstateNotSealed);
        }
        let key = DataKey::Fund(estate_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::FundExists);
        }
        if reserve_bps == 0 || i128::from(reserve_bps) > BPS {
            return Err(Error::InvalidReserveShare);
        }
        let fund = Fund {
            token: token.clone(),
            reserve_bps,
            operating: 0,
            reserve: 0,
        };
        save(&env, &key, &fund);
        FundOpened {
            estate_id,
            token,
            reserve_bps,
        }
        .publish(&env);
        Ok(())
    }

    /// Raises the reserve share for future payments. It can never be lowered.
    pub fn raise_reserve_share(env: Env, estate_id: u64, reserve_bps: u32) -> Result<(), Error> {
        estate(&env, estate_id).chair.require_auth();
        let mut fund = load_fund(&env, estate_id)?;
        if reserve_bps <= fund.reserve_bps || i128::from(reserve_bps) > BPS {
            return Err(Error::InvalidReserveShare);
        }
        fund.reserve_bps = reserve_bps;
        save(&env, &DataKey::Fund(estate_id), &fund);
        ReserveShareRaised {
            estate_id,
            reserve_bps,
        }
        .publish(&env);
        Ok(())
    }

    /// Sets the standard charge per period. The first levy is due at once. A
    /// change takes effect at the next due date, so no period is billed twice.
    pub fn set_levy(env: Env, estate_id: u64, amount: i128, period: u64) -> Result<(), Error> {
        estate(&env, estate_id).chair.require_auth();
        load_fund(&env, estate_id)?;
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        if period == 0 {
            return Err(Error::InvalidPeriod);
        }
        let now = env.ledger().timestamp();
        let (start, accrued) = match load_levy(&env, estate_id) {
            Some(old) => {
                let billed = periods_billed(&old, now);
                let start = billed
                    .checked_mul(old.period)
                    .and_then(|secs| old.start.checked_add(secs))
                    .ok_or(Error::Overflow)?;
                (start, charged(&old, now)?)
            }
            None => (now, 0),
        };
        let levy = Levy {
            amount,
            period,
            start,
            accrued,
        };
        save(&env, &DataKey::Levy(estate_id), &levy);
        LevySet {
            estate_id,
            amount,
            period,
            start,
        }
        .publish(&env);
        Ok(())
    }

    /// Pays towards a unit's levy. Anyone may pay, for example a relative abroad.
    /// The reserve share is rounded up.
    pub fn pay(
        env: Env,
        payer: Address,
        estate_id: u64,
        unit_id: u32,
        amount: i128,
    ) -> Result<(), Error> {
        payer.require_auth();
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        let mut fund = load_fund(&env, estate_id)?;
        // Traps if the unit does not exist.
        registry(&env).unit(&estate_id, &unit_id);

        let (to_operating, to_reserve) = split(amount, fund.reserve_bps)?;
        fund.reserve = add(fund.reserve, to_reserve)?;
        fund.operating = add(fund.operating, to_operating)?;
        save(&env, &DataKey::Fund(estate_id), &fund);

        let paid = add(load_paid(&env, estate_id, unit_id), amount)?;
        save(&env, &DataKey::Paid(estate_id, unit_id), &paid);

        token::TokenClient::new(&env, &fund.token).transfer(
            &payer,
            env.current_contract_address(),
            &amount,
        );
        LevyPaid {
            estate_id,
            unit_id,
            payer,
            to_operating,
            to_reserve,
        }
        .publish(&env);
        Ok(())
    }

    /// Pays a running cost. Limited to the operating balance.
    pub fn spend_operating(
        env: Env,
        estate_id: u64,
        to: Address,
        amount: i128,
        document_hash: BytesN<32>,
    ) -> Result<(), Error> {
        estate(&env, estate_id).manager.require_auth();
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        let mut fund = load_fund(&env, estate_id)?;
        if amount > fund.operating {
            return Err(Error::InsufficientOperating);
        }
        fund.operating -= amount;
        save(&env, &DataKey::Fund(estate_id), &fund);
        send(&env, &fund.token, &to, amount);
        OperatingSpent {
            estate_id,
            to,
            amount,
            document_hash,
        }
        .publish(&env);
        Ok(())
    }

    /// Pays a contractor from the reserve. Only the works contract can call this.
    pub fn release_reserve(
        env: Env,
        estate_id: u64,
        to: Address,
        amount: i128,
    ) -> Result<(), Error> {
        let works: Address = env
            .storage()
            .instance()
            .get(&DataKey::Works)
            .ok_or(Error::WorksNotSet)?;
        works.require_auth();
        if amount <= 0 {
            return Err(Error::InvalidAmount);
        }
        let mut fund = load_fund(&env, estate_id)?;
        if amount > fund.reserve {
            return Err(Error::InsufficientReserve);
        }
        fund.reserve -= amount;
        save(&env, &DataKey::Fund(estate_id), &fund);
        send(&env, &fund.token, &to, amount);
        ReserveReleased {
            estate_id,
            to,
            amount,
        }
        .publish(&env);
        Ok(())
    }

    pub fn fund(env: Env, estate_id: u64) -> Result<Fund, Error> {
        load_fund(&env, estate_id)
    }

    pub fn levy(env: Env, estate_id: u64) -> Option<Levy> {
        load_levy(&env, estate_id)
    }

    /// What a unit owes now. Negative when it has paid ahead.
    ///
    /// The unit's weight applies to everything charged so far and is rounded up
    /// once, so the total is never off by one smallest unit or more.
    pub fn balance_due(env: Env, estate_id: u64, unit_id: u32) -> Result<i128, Error> {
        let weight = registry(&env).unit(&estate_id, &unit_id).weight;
        let total = match load_levy(&env, estate_id) {
            Some(levy) => weighted(charged(&levy, env.ledger().timestamp())?, weight)?,
            None => 0,
        };
        Ok(total - load_paid(&env, estate_id, unit_id))
    }

    pub fn works(env: Env) -> Option<Address> {
        env.storage().instance().get(&DataKey::Works)
    }
}

/// A unit's share of a standard charge, rounded up.
fn weighted(charge: i128, weight: u32) -> Result<i128, Error> {
    let weight = i128::from(weight);
    let whole = (charge / BPS).checked_mul(weight).ok_or(Error::Overflow)?;
    let rest = (charge % BPS * weight + BPS - 1) / BPS;
    add(whole, rest)
}

/// Due dates that have passed under this levy.
fn periods_billed(levy: &Levy, now: u64) -> u64 {
    if now < levy.start {
        0
    } else {
        (now - levy.start) / levy.period + 1
    }
}

/// Total charged to a unit with full weight up to `now`.
fn charged(levy: &Levy, now: u64) -> Result<i128, Error> {
    levy.amount
        .checked_mul(i128::from(periods_billed(levy, now)))
        .and_then(|n| n.checked_add(levy.accrued))
        .ok_or(Error::Overflow)
}

/// Splits a payment into operating and reserve money. The reserve is rounded up.
fn split(amount: i128, reserve_bps: u32) -> Result<(i128, i128), Error> {
    let to_reserve = amount
        .checked_mul(i128::from(reserve_bps))
        .and_then(|n| n.checked_add(BPS - 1))
        .ok_or(Error::Overflow)?
        / BPS;
    Ok((amount - to_reserve, to_reserve))
}

fn add(a: i128, b: i128) -> Result<i128, Error> {
    a.checked_add(b).ok_or(Error::Overflow)
}

fn send(env: &Env, token: &Address, to: &Address, amount: i128) {
    token::TokenClient::new(env, token).transfer(&env.current_contract_address(), to, &amount);
}

/// Reads an address written by the constructor, so it is always present.
fn instance_address(env: &Env, key: &DataKey) -> Address {
    let storage = env.storage().instance();
    storage.extend_ttl(TTL_THRESHOLD, TTL_EXTEND_TO);
    storage
        .get(key)
        .unwrap_or_else(|| panic!("constructor sets this key"))
}

fn registry(env: &Env) -> RegistryClient<'_> {
    RegistryClient::new(env, &instance_address(env, &DataKey::Registry))
}

fn estate(env: &Env, estate_id: u64) -> Estate {
    registry(env).estate(&estate_id)
}

fn save<V: soroban_sdk::IntoVal<Env, soroban_sdk::Val>>(env: &Env, key: &DataKey, value: &V) {
    let storage = env.storage().persistent();
    storage.set(key, value);
    storage.extend_ttl(key, TTL_THRESHOLD, TTL_EXTEND_TO);
}

fn load_fund(env: &Env, estate_id: u64) -> Result<Fund, Error> {
    let key = DataKey::Fund(estate_id);
    env.storage()
        .persistent()
        .get(&key)
        .ok_or(Error::FundNotFound)
}

fn load_levy(env: &Env, estate_id: u64) -> Option<Levy> {
    env.storage().persistent().get(&DataKey::Levy(estate_id))
}

fn load_paid(env: &Env, estate_id: u64, unit_id: u32) -> i128 {
    env.storage()
        .persistent()
        .get(&DataKey::Paid(estate_id, unit_id))
        .unwrap_or(0)
}
