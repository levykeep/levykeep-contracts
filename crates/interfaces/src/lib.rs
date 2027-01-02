#![no_std]
//! Types and client traits shared by the Levykeep contracts.

use soroban_sdk::{contractclient, contracttype, Address, Env, String};

/// Ledgers per day at a five second close time.
pub const DAY_IN_LEDGERS: u32 = 17_280;
/// Entries are extended to this lifetime whenever they are touched.
pub const TTL_EXTEND_TO: u32 = 90 * DAY_IN_LEDGERS;
/// Entries are only extended once their lifetime falls below this.
pub const TTL_THRESHOLD: u32 = 60 * DAY_IN_LEDGERS;

/// The weight of a unit that pays the standard charge, in basis points.
pub const FULL_WEIGHT: u32 = 10_000;

/// A housing estate or condominium.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Estate {
    pub name: String,
    /// Elected representative of the owners.
    pub chair: Address,
    /// Runs the estate day to day. Never the same address as the chair.
    pub manager: Address,
    pub unit_count: u32,
    /// Once sealed, no unit can be added, so the electorate is fixed.
    pub sealed: bool,
}

/// One dwelling in an estate. Each unit carries one vote.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Unit {
    pub label: String,
    pub owner: Address,
    /// Share of the standard charge this unit pays, in basis points.
    pub weight: u32,
}

/// Balances held for one estate.
#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Fund {
    pub token: Address,
    /// Share of every payment locked in the reserve, in basis points.
    pub reserve_bps: u32,
    pub operating: i128,
    pub reserve: i128,
}

#[contractclient(name = "RegistryClient")]
pub trait RegistryInterface {
    fn estate(env: Env, estate_id: u64) -> Estate;
    fn unit(env: Env, estate_id: u64, unit_id: u32) -> Unit;
}

#[contractclient(name = "FundClient")]
pub trait FundInterface {
    fn fund(env: Env, estate_id: u64) -> Fund;
    fn release_reserve(env: Env, estate_id: u64, to: Address, amount: i128);
}
