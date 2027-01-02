#![no_std]
//! Levykeep works: the only route by which reserve money can be spent.
//!
//! Quoting -> Voting -> Approved -> Paid, or Rejected / Cancelled on the way.
//! The manager collects quotes, the owners vote, the chair confirms the job.
//! A quote can be split into stages, which the chair confirms one at a time.

use levykeep_interfaces::{Estate, FundClient, RegistryClient, TTL_EXTEND_TO, TTL_THRESHOLD};
use soroban_sdk::{
    contract, contracterror, contractevent, contractimpl, contracttype, Address, BytesN, Env,
    String, Vec,
};

#[cfg(test)]
mod test;

/// Quotes needed before a vote can open.
pub const MIN_QUOTES: u32 = 2;
/// Most quotes one job can hold.
pub const MAX_QUOTES: u32 = 10;
/// Most stages one quote can be split into.
pub const MAX_STAGES: u32 = 12;
/// Longest voting window, in seconds.
pub const MAX_VOTING_SECS: u64 = 60 * 24 * 60 * 60;
/// Longest accepted title, in bytes.
pub const MAX_TITLE_LEN: u32 = 96;
/// Most jobs returned by one `works_of` call.
pub const MAX_PAGE: u32 = 50;

#[contracterror]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Error {
    /// No job has this id.
    WorkNotFound = 1,
    /// The job has no quote with this id.
    QuoteNotFound = 2,
    /// Only the chair or the manager can propose a job.
    NotEstateOfficer = 3,
    /// The estate must be sealed before jobs are proposed.
    EstateNotSealed = 4,
    /// The title is empty or longer than `MAX_TITLE_LEN` bytes.
    InvalidTitle = 5,
    /// The amount must be above zero.
    InvalidAmount = 6,
    /// The job's current status does not allow this step.
    WrongStatus = 7,
    /// The job already holds `MAX_QUOTES` quotes.
    TooManyQuotes = 8,
    /// This contractor has already quoted for the job.
    DuplicateContractor = 9,
    /// The chair and the manager cannot be contractors.
    ContractorIsOfficer = 10,
    /// A vote needs at least `MIN_QUOTES` quotes.
    NotEnoughQuotes = 11,
    /// The voting period is shorter or longer than allowed.
    InvalidVotingPeriod = 12,
    /// The voting deadline has passed.
    VotingEnded = 13,
    /// The voting deadline has not passed yet.
    VotingStillOpen = 14,
    /// This unit has already voted on the job.
    AlreadyVoted = 15,
    /// The result does not fit in the number type.
    Overflow = 16,
    /// The reserve cannot cover this quote on top of money already promised to other jobs.
    ReserveTooLow = 17,
    /// A quote needs between one and `MAX_STAGES` stages.
    InvalidStages = 18,
    /// This is not the next stage to pay, or the job is paid in stages.
    WrongStage = 19,
}

#[contracttype]
#[derive(Clone)]
enum DataKey {
    Registry,
    Fund,
    MinVotingSecs,
    NextWork,
    Work(u64),
    Quote(u64, u32),
    Vote(u64, u32),
    /// Jobs proposed for an estate.
    EstateWorks(u64),
    /// An estate's nth job, counting from 1.
    EstateWork(u64, u32),
    /// Reserve money promised to jobs that are being voted on or approved.
    Committed(u64),
}

#[contracttype]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u32)]
pub enum Status {
    Quoting = 0,
    Voting = 1,
    Approved = 2,
    Rejected = 3,
    Paid = 4,
    Cancelled = 5,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Work {
    pub estate_id: u64,
    pub title: String,
    /// SHA-256 of the scope of work.
    pub scope_hash: BytesN<32>,
    pub status: Status,
    pub quote_count: u32,
    /// Quote put to the vote. Zero until voting opens.
    pub chosen_quote: u32,
    pub yes: u32,
    pub no: u32,
    /// Votes are accepted before this time. Zero until voting opens.
    pub deadline: u64,
    /// Stages of the chosen quote paid so far.
    pub stages_paid: u32,
}

#[contracttype]
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Quote {
    pub contractor: Address,
    pub amount: i128,
    /// What each stage pays, in order. Adds up to `amount`.
    pub stages: Vec<i128>,
    /// SHA-256 of the quote document.
    pub document_hash: BytesN<32>,
}

#[contractevent]
pub struct WorkProposed {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub work_id: u64,
    pub proposer: Address,
    pub title: String,
    pub scope_hash: BytesN<32>,
}

#[contractevent]
pub struct QuoteAdded {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub work_id: u64,
    pub quote_id: u32,
    pub contractor: Address,
    pub amount: i128,
    pub document_hash: BytesN<32>,
}

#[contractevent]
pub struct VoteOpened {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub work_id: u64,
    pub quote_id: u32,
    pub deadline: u64,
}

#[contractevent]
pub struct VoteCast {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub work_id: u64,
    pub unit_id: u32,
    pub approve: bool,
}

#[contractevent]
pub struct StatusChanged {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub work_id: u64,
    pub status: Status,
}

/// A stage of a job with more than one stage was paid.
#[contractevent]
pub struct StagePaid {
    #[topic]
    pub estate_id: u64,
    #[topic]
    pub work_id: u64,
    /// Counts from 1.
    pub stage: u32,
    pub amount: i128,
}

#[contract]
pub struct WorksContract;

#[contractimpl]
impl WorksContract {
    /// `min_voting_secs` is the shortest vote this deployment allows.
    pub fn __constructor(env: Env, registry: Address, fund: Address, min_voting_secs: u64) {
        let storage = env.storage().instance();
        storage.set(&DataKey::Registry, &registry);
        storage.set(&DataKey::Fund, &fund);
        storage.set(&DataKey::MinVotingSecs, &min_voting_secs);
        storage.extend_ttl(TTL_THRESHOLD, TTL_EXTEND_TO);
    }

    /// Proposes a job. The proposer must be the estate's chair or manager.
    pub fn propose(
        env: Env,
        proposer: Address,
        estate_id: u64,
        title: String,
        scope_hash: BytesN<32>,
    ) -> Result<u64, Error> {
        proposer.require_auth();
        let estate = estate(&env, estate_id);
        if proposer != estate.chair && proposer != estate.manager {
            return Err(Error::NotEstateOfficer);
        }
        if !estate.sealed {
            return Err(Error::EstateNotSealed);
        }
        if title.is_empty() || title.len() > MAX_TITLE_LEN {
            return Err(Error::InvalidTitle);
        }

        let storage = env.storage().instance();
        let work_id: u64 = storage.get(&DataKey::NextWork).unwrap_or(1);
        let next = work_id.checked_add(1).ok_or(Error::Overflow)?;
        storage.set(&DataKey::NextWork, &next);

        let work = Work {
            estate_id,
            title: title.clone(),
            scope_hash: scope_hash.clone(),
            status: Status::Quoting,
            quote_count: 0,
            chosen_quote: 0,
            yes: 0,
            no: 0,
            deadline: 0,
            stages_paid: 0,
        };
        save(&env, &DataKey::Work(work_id), &work);
        let position = estate_works(&env, estate_id)
            .checked_add(1)
            .ok_or(Error::Overflow)?;
        save(&env, &DataKey::EstateWorks(estate_id), &position);
        save(&env, &DataKey::EstateWork(estate_id, position), &work_id);
        WorkProposed {
            estate_id,
            work_id,
            proposer,
            title,
            scope_hash,
        }
        .publish(&env);
        Ok(work_id)
    }

    /// Records a contractor's quote, paid in full when the job is done. Each
    /// contractor can quote once per job, and the chair and manager cannot quote
    /// at all.
    pub fn add_quote(
        env: Env,
        work_id: u64,
        contractor: Address,
        amount: i128,
        document_hash: BytesN<32>,
    ) -> Result<u32, Error> {
        let stages = Vec::from_array(&env, [amount]);
        Self::add_staged_quote(env, work_id, contractor, stages, document_hash)
    }

    /// Records a quote that is paid in stages, for example a deposit and the
    /// rest. The quoted amount is the sum of the stages.
    pub fn add_staged_quote(
        env: Env,
        work_id: u64,
        contractor: Address,
        stages: Vec<i128>,
        document_hash: BytesN<32>,
    ) -> Result<u32, Error> {
        let mut work = load_work(&env, work_id)?;
        let estate = estate(&env, work.estate_id);
        estate.manager.require_auth();
        expect_status(&work, Status::Quoting)?;
        if stages.is_empty() || stages.len() > MAX_STAGES {
            return Err(Error::InvalidStages);
        }
        let mut amount: i128 = 0;
        for stage in stages.iter() {
            if stage <= 0 {
                return Err(Error::InvalidAmount);
            }
            amount = amount.checked_add(stage).ok_or(Error::Overflow)?;
        }
        if contractor == estate.chair || contractor == estate.manager {
            return Err(Error::ContractorIsOfficer);
        }
        if work.quote_count >= MAX_QUOTES {
            return Err(Error::TooManyQuotes);
        }
        for id in 1..=work.quote_count {
            if load_quote(&env, work_id, id)?.contractor == contractor {
                return Err(Error::DuplicateContractor);
            }
        }

        let quote_id = work.quote_count + 1;
        work.quote_count = quote_id;
        save(&env, &DataKey::Work(work_id), &work);
        let quote = Quote {
            contractor: contractor.clone(),
            amount,
            stages,
            document_hash: document_hash.clone(),
        };
        save(&env, &DataKey::Quote(work_id, quote_id), &quote);
        QuoteAdded {
            estate_id: work.estate_id,
            work_id,
            quote_id,
            contractor,
            amount,
            document_hash,
        }
        .publish(&env);
        Ok(quote_id)
    }

    /// Puts one quote to the owners and sets its amount aside in the reserve.
    /// Quotes are frozen from here on.
    pub fn open_vote(env: Env, work_id: u64, quote_id: u32, voting_secs: u64) -> Result<(), Error> {
        let mut work = load_work(&env, work_id)?;
        estate(&env, work.estate_id).manager.require_auth();
        expect_status(&work, Status::Quoting)?;
        if work.quote_count < MIN_QUOTES {
            return Err(Error::NotEnoughQuotes);
        }
        let quote = load_quote(&env, work_id, quote_id)?;
        if voting_secs < min_voting_secs(&env) || voting_secs > MAX_VOTING_SECS {
            return Err(Error::InvalidVotingPeriod);
        }
        let reserve = fund(&env).fund(&work.estate_id).reserve;
        let committed = load_committed(&env, work.estate_id)
            .checked_add(quote.amount)
            .ok_or(Error::Overflow)?;
        if committed > reserve {
            return Err(Error::ReserveTooLow);
        }
        save(&env, &DataKey::Committed(work.estate_id), &committed);
        work.status = Status::Voting;
        work.chosen_quote = quote_id;
        work.deadline = env
            .ledger()
            .timestamp()
            .checked_add(voting_secs)
            .ok_or(Error::Overflow)?;
        save(&env, &DataKey::Work(work_id), &work);
        VoteOpened {
            estate_id: work.estate_id,
            work_id,
            quote_id,
            deadline: work.deadline,
        }
        .publish(&env);
        Ok(())
    }

    /// Casts a unit's vote. The job is approved once more than half of all units
    /// say yes, and rejected once that can no longer happen.
    pub fn vote(env: Env, work_id: u64, unit_id: u32, approve: bool) -> Result<(), Error> {
        let mut work = load_work(&env, work_id)?;
        let registry = registry(&env);
        registry
            .unit(&work.estate_id, &unit_id)
            .owner
            .require_auth();
        expect_status(&work, Status::Voting)?;
        if env.ledger().timestamp() >= work.deadline {
            return Err(Error::VotingEnded);
        }
        let key = DataKey::Vote(work_id, unit_id);
        if env.storage().persistent().has(&key) {
            return Err(Error::AlreadyVoted);
        }
        save(&env, &key, &approve);
        if approve {
            work.yes += 1;
        } else {
            work.no += 1;
        }
        VoteCast {
            estate_id: work.estate_id,
            work_id,
            unit_id,
            approve,
        }
        .publish(&env);

        let units = u64::from(registry.estate(&work.estate_id).unit_count);
        if u64::from(work.yes) * 2 > units {
            set_status(&env, work_id, &mut work, Status::Approved);
        } else if u64::from(work.no) * 2 >= units {
            release(&env, work_id, &work)?;
            set_status(&env, work_id, &mut work, Status::Rejected);
        } else {
            save(&env, &DataKey::Work(work_id), &work);
        }
        Ok(())
    }

    /// Rejects a job whose deadline passed without a majority. Anyone can call it.
    pub fn close_vote(env: Env, work_id: u64) -> Result<(), Error> {
        let mut work = load_work(&env, work_id)?;
        expect_status(&work, Status::Voting)?;
        if env.ledger().timestamp() < work.deadline {
            return Err(Error::VotingStillOpen);
        }
        release(&env, work_id, &work)?;
        set_status(&env, work_id, &mut work, Status::Rejected);
        Ok(())
    }

    /// Confirms the job is done and pays the chosen contractor from the reserve.
    /// Refused for quotes with several stages; use `confirm_stage` for those.
    pub fn confirm_and_pay(env: Env, work_id: u64) -> Result<(), Error> {
        let work = load_work(&env, work_id)?;
        let estate = chair_of(&env, &work);
        expect_status(&work, Status::Approved)?;
        let quote = load_quote(&env, work_id, work.chosen_quote)?;
        if quote.stages.len() != 1 {
            return Err(Error::WrongStage);
        }
        pay_stage(&env, work_id, work, &quote, &estate)
    }

    /// Confirms one stage is done and pays it. Stages count from 1 and are paid
    /// in order. Naming the stage means a repeated call cannot pay the next one.
    pub fn confirm_stage(env: Env, work_id: u64, stage: u32) -> Result<(), Error> {
        let work = load_work(&env, work_id)?;
        let estate = chair_of(&env, &work);
        expect_status(&work, Status::Approved)?;
        if stage != work.stages_paid + 1 {
            return Err(Error::WrongStage);
        }
        let quote = load_quote(&env, work_id, work.chosen_quote)?;
        pay_stage(&env, work_id, work, &quote, &estate)
    }

    /// Drops a job that is not fully paid, for example when a contractor pulls
    /// out. Stages already paid stay paid.
    pub fn cancel(env: Env, work_id: u64) -> Result<(), Error> {
        let mut work = load_work(&env, work_id)?;
        estate(&env, work.estate_id).chair.require_auth();
        match work.status {
            Status::Quoting | Status::Voting | Status::Approved => {
                release(&env, work_id, &work)?;
                set_status(&env, work_id, &mut work, Status::Cancelled);
                Ok(())
            }
            _ => Err(Error::WrongStatus),
        }
    }

    pub fn work(env: Env, work_id: u64) -> Result<Work, Error> {
        load_work(&env, work_id)
    }

    pub fn quote(env: Env, work_id: u64, quote_id: u32) -> Result<Quote, Error> {
        load_quote(&env, work_id, quote_id)
    }

    /// Ids of an estate's jobs, oldest first. `start` counts from 1 and `limit`
    /// is capped at `MAX_PAGE`.
    pub fn works_of(env: Env, estate_id: u64, start: u32, limit: u32) -> Vec<u64> {
        let first = start.max(1);
        let last = first
            .saturating_add(limit.min(MAX_PAGE))
            .saturating_sub(1)
            .min(estate_works(&env, estate_id));
        let mut ids = Vec::new(&env);
        for position in first..=last {
            let key = DataKey::EstateWork(estate_id, position);
            if let Some(id) = env.storage().persistent().get(&key) {
                ids.push_back(id);
            }
        }
        ids
    }

    /// Number of jobs proposed for an estate.
    pub fn works_count_of(env: Env, estate_id: u64) -> u32 {
        estate_works(&env, estate_id)
    }

    /// Reserve money set aside for jobs under vote or approved.
    pub fn committed(env: Env, estate_id: u64) -> i128 {
        load_committed(&env, estate_id)
    }

    /// How a unit voted, or nothing if it has not voted.
    pub fn vote_of(env: Env, work_id: u64, unit_id: u32) -> Option<bool> {
        env.storage()
            .persistent()
            .get(&DataKey::Vote(work_id, unit_id))
    }

    /// Number of jobs proposed so far, across all estates.
    pub fn work_count(env: Env) -> u64 {
        let next: u64 = env
            .storage()
            .instance()
            .get(&DataKey::NextWork)
            .unwrap_or(1);
        next - 1
    }

    pub fn min_voting_secs(env: Env) -> u64 {
        min_voting_secs(&env)
    }
}

/// Loads the job's estate and checks that its chair signed.
fn chair_of(env: &Env, work: &Work) -> Estate {
    let estate = estate(env, work.estate_id);
    estate.chair.require_auth();
    estate
}

/// Pays the next stage of an approved job. The last one completes the job.
fn pay_stage(
    env: &Env,
    work_id: u64,
    mut work: Work,
    quote: &Quote,
    estate: &Estate,
) -> Result<(), Error> {
    // The chair or manager may have changed since this contractor quoted.
    if quote.contractor == estate.chair || quote.contractor == estate.manager {
        return Err(Error::ContractorIsOfficer);
    }
    let amount = quote
        .stages
        .get(work.stages_paid)
        .ok_or(Error::WrongStage)?;
    uncommit(env, work.estate_id, amount);
    work.stages_paid += 1;
    if quote.stages.len() > 1 {
        StagePaid {
            estate_id: work.estate_id,
            work_id,
            stage: work.stages_paid,
            amount,
        }
        .publish(env);
    }
    if work.stages_paid == quote.stages.len() {
        set_status(env, work_id, &mut work, Status::Paid);
    } else {
        save(env, &DataKey::Work(work_id), &work);
    }
    fund(env).release_reserve(&work.estate_id, &quote.contractor, &amount);
    Ok(())
}

/// Frees the money still set aside for a job. Jobs collecting quotes hold none.
fn release(env: &Env, work_id: u64, work: &Work) -> Result<(), Error> {
    if work.chosen_quote == 0 {
        return Ok(());
    }
    let quote = load_quote(env, work_id, work.chosen_quote)?;
    let unpaid = quote.stages.iter().skip(work.stages_paid as usize).sum();
    uncommit(env, work.estate_id, unpaid);
    Ok(())
}

fn uncommit(env: &Env, estate_id: u64, amount: i128) {
    let left = load_committed(env, estate_id) - amount;
    save(env, &DataKey::Committed(estate_id), &left);
}

fn load_committed(env: &Env, estate_id: u64) -> i128 {
    env.storage()
        .persistent()
        .get(&DataKey::Committed(estate_id))
        .unwrap_or(0)
}

fn estate_works(env: &Env, estate_id: u64) -> u32 {
    env.storage()
        .persistent()
        .get(&DataKey::EstateWorks(estate_id))
        .unwrap_or(0)
}

fn fund(env: &Env) -> FundClient<'_> {
    FundClient::new(env, &instance_address(env, &DataKey::Fund))
}

fn expect_status(work: &Work, status: Status) -> Result<(), Error> {
    if work.status == status {
        Ok(())
    } else {
        Err(Error::WrongStatus)
    }
}

fn set_status(env: &Env, work_id: u64, work: &mut Work, status: Status) {
    work.status = status;
    save(env, &DataKey::Work(work_id), work);
    StatusChanged {
        estate_id: work.estate_id,
        work_id,
        status,
    }
    .publish(env);
}

fn min_voting_secs(env: &Env) -> u64 {
    env.storage()
        .instance()
        .get(&DataKey::MinVotingSecs)
        .unwrap_or(MAX_VOTING_SECS)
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

fn load_work(env: &Env, work_id: u64) -> Result<Work, Error> {
    env.storage()
        .persistent()
        .get(&DataKey::Work(work_id))
        .ok_or(Error::WorkNotFound)
}

fn load_quote(env: &Env, work_id: u64, quote_id: u32) -> Result<Quote, Error> {
    env.storage()
        .persistent()
        .get(&DataKey::Quote(work_id, quote_id))
        .ok_or(Error::QuoteNotFound)
}
