extern crate std;

use super::*;
use levykeep_fund::{FundContract, FundContractClient};
use levykeep_registry::{Registry, RegistryClient as RegistryTestClient};
use soroban_sdk::{
    testutils::{Address as _, Ledger, MockAuth, MockAuthInvoke},
    token::{StellarAssetClient, TokenClient},
    IntoVal,
};
use std::vec::Vec;

const HOUR: u64 = 3_600;

struct Setup {
    env: Env,
    works: WorksContractClient<'static>,
    fund: FundContractClient<'static>,
    registry: RegistryTestClient<'static>,
    token: TokenClient<'static>,
    chair: Address,
    manager: Address,
    owners: Vec<Address>,
    estate: u64,
}

/// Three contracts wired together, `units` units, and 1,000 in the reserve.
fn setup(units: usize) -> Setup {
    let env = Env::default();
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000_000);
    let admin = Address::generate(&env);
    let chair = Address::generate(&env);
    let manager = Address::generate(&env);
    let owners: Vec<Address> = (0..units).map(|_| Address::generate(&env)).collect();

    let registry = RegistryTestClient::new(&env, &env.register(Registry, (HOUR,)));
    let estate = registry.create_estate(&chair, &manager, &String::from_str(&env, "Palm Court"));
    for owner in &owners {
        registry.add_unit(&estate, &String::from_str(&env, "unit"), owner);
    }
    registry.seal_units(&estate);

    let fund_id = env.register(FundContract, (admin.clone(), registry.address.clone()));
    let fund = FundContractClient::new(&env, &fund_id);
    let works_id = env.register(
        WorksContract,
        (registry.address.clone(), fund_id.clone(), HOUR),
    );
    let works = WorksContractClient::new(&env, &works_id);
    fund.set_works(&works_id);

    let sac = env.register_stellar_asset_contract_v2(admin);
    let token = TokenClient::new(&env, &sac.address());
    StellarAssetClient::new(&env, &sac.address()).mint(&owners[0], &2_000);
    fund.open_fund(&estate, &token.address, &5_000);
    fund.pay(&owners[0], &estate, &1, &2_000);
    Setup {
        env,
        works,
        fund,
        registry,
        token,
        chair,
        manager,
        owners,
        estate,
    }
}

impl Setup {
    fn hash(&self) -> BytesN<32> {
        BytesN::from_array(&self.env, &[1; 32])
    }
    fn propose(&self) -> u64 {
        self.works.propose(
            &self.manager,
            &self.estate,
            &String::from_str(&self.env, "Replace borehole pump"),
            &self.hash(),
        )
    }
    fn quote(&self, work: u64, amount: i128) -> Address {
        let contractor = Address::generate(&self.env);
        self.works
            .add_quote(&work, &contractor, &amount, &self.hash());
        contractor
    }
    /// A job with two quotes and voting open on the first. Returns its contractor.
    fn voting(&self, amount: i128) -> (u64, Address) {
        let work = self.propose();
        let contractor = self.quote(work, amount);
        self.quote(work, amount + 50);
        self.works.open_vote(&work, &1, &HOUR);
        (work, contractor)
    }
    fn stages(&self, amounts: &[i128]) -> soroban_sdk::Vec<i128> {
        soroban_sdk::Vec::from_slice(&self.env, amounts)
    }
    /// An approved job paid in stages. Needs a setup with one unit.
    fn approved_in_stages(&self, amounts: &[i128]) -> (u64, Address) {
        let work = self.propose();
        let contractor = Address::generate(&self.env);
        self.works
            .add_staged_quote(&work, &contractor, &self.stages(amounts), &self.hash());
        self.quote(work, 900);
        self.works.open_vote(&work, &1, &HOUR);
        self.works.vote(&work, &1, &true);
        (work, contractor)
    }
    fn status(&self, work: u64) -> Status {
        self.works.work(&work).status
    }
}

#[test]
fn full_flow_pays_the_contractor_from_the_reserve() {
    let s = setup(3);
    let (work, contractor) = s.voting(600);
    s.works.vote(&work, &1, &true);
    assert_eq!(s.status(work), Status::Voting);
    s.works.vote(&work, &2, &true);
    assert_eq!(s.status(work), Status::Approved);
    s.works.confirm_and_pay(&work);
    assert_eq!(s.status(work), Status::Paid);
    assert_eq!(s.token.balance(&contractor), 600);
    let fund = s.fund.fund(&s.estate);
    assert_eq!((fund.operating, fund.reserve), (1_000, 400));
}

#[test]
fn chair_signature_alone_is_enough_to_settle() {
    let s = setup(1);
    let (work, contractor) = s.voting(600);
    s.works.vote(&work, &1, &true);
    s.works
        .mock_auths(&[MockAuth {
            address: &s.chair,
            invoke: &MockAuthInvoke {
                contract: &s.works.address,
                fn_name: "confirm_and_pay",
                args: (work,).into_val(&s.env),
                sub_invokes: &[],
            },
        }])
        .confirm_and_pay(&work);
    assert_eq!(s.token.balance(&contractor), 600);
}

#[test]
fn manager_cannot_confirm_payment() {
    let s = setup(1);
    let (work, _) = s.voting(600);
    s.works.vote(&work, &1, &true);
    let result = s
        .works
        .mock_auths(&[MockAuth {
            address: &s.manager,
            invoke: &MockAuthInvoke {
                contract: &s.works.address,
                fn_name: "confirm_and_pay",
                args: (work,).into_val(&s.env),
                sub_invokes: &[],
            },
        }])
        .try_confirm_and_pay(&work);
    assert!(result.is_err());
    assert_eq!(s.fund.fund(&s.estate).reserve, 1_000);
}

#[test]
fn a_job_is_paid_once() {
    let s = setup(1);
    let (work, _) = s.voting(100);
    s.works.vote(&work, &1, &true);
    s.works.confirm_and_pay(&work);
    assert_eq!(
        s.works.try_confirm_and_pay(&work),
        Err(Ok(Error::WrongStatus))
    );
    assert_eq!(s.works.try_cancel(&work), Err(Ok(Error::WrongStatus)));
    assert_eq!(s.fund.fund(&s.estate).reserve, 900);
}

#[test]
fn half_the_units_is_not_a_majority() {
    let s = setup(4);
    let (work, _) = s.voting(100);
    s.works.vote(&work, &1, &true);
    s.works.vote(&work, &2, &true);
    assert_eq!(s.status(work), Status::Voting);
    s.works.vote(&work, &3, &false);
    s.works.vote(&work, &4, &false);
    assert_eq!(s.status(work), Status::Rejected);
}

#[test]
fn selling_a_unit_does_not_give_a_second_vote() {
    let s = setup(3);
    let (work, _) = s.voting(100);
    s.works.vote(&work, &1, &true);
    s.registry
        .transfer_unit(&s.estate, &1, &Address::generate(&s.env));
    assert_eq!(
        s.works.try_vote(&work, &1, &true),
        Err(Ok(Error::AlreadyVoted))
    );
    assert_eq!(s.works.vote_of(&work, &1), Some(true));
    assert_eq!(s.works.vote_of(&work, &2), None);
}

#[test]
fn only_the_unit_owner_votes() {
    let s = setup(3);
    let (work, _) = s.voting(100);
    let result = s
        .works
        .mock_auths(&[MockAuth {
            address: &s.owners[1],
            invoke: &MockAuthInvoke {
                contract: &s.works.address,
                fn_name: "vote",
                args: (work, 1_u32, true).into_val(&s.env),
                sub_invokes: &[],
            },
        }])
        .try_vote(&work, &1, &true);
    assert!(result.is_err());
}

#[test]
fn late_votes_fail_and_anyone_can_close() {
    let s = setup(3);
    let (work, _) = s.voting(100);
    assert_eq!(
        s.works.try_close_vote(&work),
        Err(Ok(Error::VotingStillOpen))
    );
    s.env.ledger().with_mut(|l| l.timestamp += HOUR);
    assert_eq!(
        s.works.try_vote(&work, &1, &true),
        Err(Ok(Error::VotingEnded))
    );
    s.works.close_vote(&work);
    assert_eq!(s.status(work), Status::Rejected);
}

#[test]
fn a_vote_needs_two_contractors_and_a_fair_window() {
    let s = setup(1);
    let work = s.propose();
    let contractor = s.quote(work, 100);
    assert_eq!(
        s.works.try_open_vote(&work, &1, &HOUR),
        Err(Ok(Error::NotEnoughQuotes))
    );
    assert_eq!(
        s.works.try_add_quote(&work, &contractor, &90, &s.hash()),
        Err(Ok(Error::DuplicateContractor))
    );
    s.quote(work, 120);
    for secs in [HOUR - 1, MAX_VOTING_SECS + 1] {
        assert_eq!(
            s.works.try_open_vote(&work, &1, &secs),
            Err(Ok(Error::InvalidVotingPeriod))
        );
    }
    assert_eq!(
        s.works.try_open_vote(&work, &3, &HOUR),
        Err(Ok(Error::QuoteNotFound))
    );
}

#[test]
fn officers_cannot_quote_and_strangers_cannot_propose() {
    let s = setup(1);
    let work = s.propose();
    for officer in [&s.chair, &s.manager] {
        assert_eq!(
            s.works.try_add_quote(&work, officer, &100, &s.hash()),
            Err(Ok(Error::ContractorIsOfficer))
        );
    }
    assert_eq!(
        s.works.try_propose(
            &s.owners[0],
            &s.estate,
            &String::from_str(&s.env, "x"),
            &s.hash()
        ),
        Err(Ok(Error::NotEstateOfficer))
    );
}

#[test]
fn quotes_are_capped_and_frozen_once_voting_opens() {
    let s = setup(1);
    let work = s.propose();
    for _ in 0..MAX_QUOTES {
        s.quote(work, 100);
    }
    let extra = Address::generate(&s.env);
    assert_eq!(
        s.works.try_add_quote(&work, &extra, &1, &s.hash()),
        Err(Ok(Error::TooManyQuotes))
    );
    let (open, _) = s.voting(100);
    assert_eq!(
        s.works.try_add_quote(&open, &extra, &1, &s.hash()),
        Err(Ok(Error::WrongStatus))
    );
}

#[test]
fn a_vote_cannot_open_beyond_the_reserve() {
    let s = setup(1);
    let work = s.propose();
    s.quote(work, 1_001);
    s.quote(work, 1_000);
    assert_eq!(
        s.works.try_open_vote(&work, &1, &HOUR),
        Err(Ok(Error::ReserveTooLow))
    );
    s.works.open_vote(&work, &2, &HOUR);
    assert_eq!(s.works.committed(&s.estate), 1_000);
}

#[test]
fn two_jobs_cannot_share_the_same_money() {
    let s = setup(1);
    let (first, _) = s.voting(600);
    let second = s.propose();
    s.quote(second, 500);
    s.quote(second, 400);
    assert_eq!(
        s.works.try_open_vote(&second, &1, &HOUR),
        Err(Ok(Error::ReserveTooLow))
    );
    s.works.open_vote(&second, &2, &HOUR);
    for work in [first, second] {
        s.works.vote(&work, &1, &true);
        s.works.confirm_and_pay(&work);
    }
    assert_eq!(s.works.committed(&s.estate), 0);
    assert_eq!(s.fund.fund(&s.estate).reserve, 0);
}

#[test]
fn every_way_out_frees_the_money() {
    let s = setup(1);
    let (rejected, _) = s.voting(1_000);
    s.works.vote(&rejected, &1, &false);
    assert_eq!(s.works.committed(&s.estate), 0);

    let (expired, _) = s.voting(1_000);
    s.env.ledger().with_mut(|l| l.timestamp += HOUR);
    s.works.close_vote(&expired);
    assert_eq!(s.works.committed(&s.estate), 0);

    let (cancelled, _) = s.voting(1_000);
    s.works.cancel(&cancelled);
    assert_eq!(s.works.committed(&s.estate), 0);

    let quoting = s.propose();
    s.quote(quoting, 1_000);
    s.works.cancel(&quoting);
    assert_eq!(s.works.committed(&s.estate), 0);
}

#[test]
fn a_contractor_who_becomes_an_officer_is_not_paid() {
    let s = setup(1);
    let (work, contractor) = s.voting(600);
    s.works.vote(&work, &1, &true);
    s.registry.vote_chair(&s.estate, &1, &contractor);
    assert_eq!(s.registry.estate(&s.estate).chair, contractor);
    assert_eq!(
        s.works.try_confirm_and_pay(&work),
        Err(Ok(Error::ContractorIsOfficer))
    );
    assert_eq!(s.token.balance(&contractor), 0);
}

#[test]
fn a_new_chair_can_settle_approved_jobs() {
    let s = setup(1);
    let (work, contractor) = s.voting(600);
    s.works.vote(&work, &1, &true);
    s.registry.vote_chair(&s.estate, &1, &s.owners[0]);
    s.works.confirm_and_pay(&work);
    assert_eq!(s.token.balance(&contractor), 600);
}

#[test]
fn jobs_are_listed_per_estate_in_pages() {
    let s = setup(1);
    let other = s
        .registry
        .create_estate(&s.chair, &s.manager, &String::from_str(&s.env, "Elm"));
    s.registry
        .add_unit(&other, &String::from_str(&s.env, "B1"), &s.owners[0]);
    s.registry.seal_units(&other);
    let title = String::from_str(&s.env, "Job");
    for estate in [s.estate, other, s.estate, other, s.estate] {
        s.works.propose(&s.manager, &estate, &title, &s.hash());
    }
    let ids = |estate: u64, start: u32, limit: u32| -> Vec<u64> {
        s.works.works_of(&estate, &start, &limit).iter().collect()
    };
    assert_eq!(ids(s.estate, 1, 50), [1, 3, 5]);
    assert_eq!(ids(s.estate, 0, 2), [1, 3]);
    assert_eq!(ids(s.estate, 3, u32::MAX), [5]);
    assert!(ids(s.estate, 4, 10).is_empty());
    assert!(ids(s.estate, 1, 0).is_empty());
    assert_eq!(ids(other, 1, 50), [2, 4]);
    assert_eq!(s.works.works_count_of(&s.estate), 3);
}

#[test]
fn chair_cancels_an_approved_job() {
    let s = setup(1);
    let (work, _) = s.voting(100);
    s.works.vote(&work, &1, &true);
    s.works.cancel(&work);
    assert_eq!(
        s.works.try_confirm_and_pay(&work),
        Err(Ok(Error::WrongStatus))
    );
}

#[test]
fn stages_are_confirmed_one_at_a_time() {
    let s = setup(1);
    let (work, contractor) = s.approved_in_stages(&[200, 300, 100]);
    assert_eq!(s.works.quote(&work, &1).amount, 600);
    assert_eq!(s.works.committed(&s.estate), 600);

    for (stage, paid, status) in [
        (1, 200, Status::Approved),
        (2, 500, Status::Approved),
        (3, 600, Status::Paid),
    ] {
        s.works.confirm_stage(&work, &stage);
        assert_eq!(s.token.balance(&contractor), paid);
        assert_eq!(s.works.committed(&s.estate), 600 - paid);
        assert_eq!(s.fund.fund(&s.estate).reserve, 1_000 - paid);
        assert_eq!(s.works.work(&work).stages_paid, stage);
        assert_eq!(s.status(work), status);
    }
    assert_eq!(
        s.works.try_confirm_stage(&work, &4),
        Err(Ok(Error::WrongStatus))
    );
    assert_eq!(s.works.try_cancel(&work), Err(Ok(Error::WrongStatus)));
}

#[test]
fn a_repeated_or_skipped_stage_pays_nothing() {
    let s = setup(1);
    let (work, contractor) = s.approved_in_stages(&[200, 300, 100]);
    s.works.confirm_stage(&work, &1);
    for stage in [0, 1, 3, u32::MAX] {
        assert_eq!(
            s.works.try_confirm_stage(&work, &stage),
            Err(Ok(Error::WrongStage))
        );
    }
    // The old call does not say which stage it means.
    assert_eq!(
        s.works.try_confirm_and_pay(&work),
        Err(Ok(Error::WrongStage))
    );
    assert_eq!(s.token.balance(&contractor), 200);
    assert_eq!(s.works.committed(&s.estate), 400);
}

#[test]
fn only_the_chair_confirms_a_stage() {
    let s = setup(1);
    let (work, contractor) = s.approved_in_stages(&[200, 300]);
    let confirm = |signer: &Address| {
        s.works
            .mock_auths(&[MockAuth {
                address: signer,
                invoke: &MockAuthInvoke {
                    contract: &s.works.address,
                    fn_name: "confirm_stage",
                    args: (work, 1_u32).into_val(&s.env),
                    sub_invokes: &[],
                },
            }])
            .try_confirm_stage(&work, &1)
            .is_ok()
    };
    assert!(!confirm(&s.manager));
    assert!(!confirm(&contractor));
    assert!(!confirm(&s.owners[0]));
    assert!(confirm(&s.chair));
}

#[test]
fn stages_wait_for_the_owners() {
    let s = setup(1);
    let work = s.propose();
    let contractor = Address::generate(&s.env);
    s.works
        .add_staged_quote(&work, &contractor, &s.stages(&[200, 300]), &s.hash());
    s.quote(work, 900);
    assert_eq!(
        s.works.try_confirm_stage(&work, &1),
        Err(Ok(Error::WrongStatus))
    );
    s.works.open_vote(&work, &1, &HOUR);
    assert_eq!(
        s.works.try_confirm_stage(&work, &1),
        Err(Ok(Error::WrongStatus))
    );
}

#[test]
fn cancelling_stops_the_remaining_stages_only() {
    let s = setup(1);
    let (work, contractor) = s.approved_in_stages(&[200, 300, 100]);
    s.works.confirm_stage(&work, &1);
    s.works.cancel(&work);
    assert_eq!(s.status(work), Status::Cancelled);
    assert_eq!(
        s.works.try_confirm_stage(&work, &2),
        Err(Ok(Error::WrongStatus))
    );
    assert_eq!(s.token.balance(&contractor), 200);
    assert_eq!(s.works.work(&work).stages_paid, 1);
    // The 400 that was not paid is free again for other jobs.
    assert_eq!(s.works.committed(&s.estate), 0);
    let (next, _) = s.voting(800);
    assert_eq!(s.status(next), Status::Voting);
}

#[test]
fn a_contractor_who_becomes_an_officer_gets_no_further_stages() {
    let s = setup(1);
    let (work, contractor) = s.approved_in_stages(&[200, 300]);
    s.works.confirm_stage(&work, &1);
    s.registry.set_manager(&s.estate, &contractor);
    assert_eq!(
        s.works.try_confirm_stage(&work, &2),
        Err(Ok(Error::ContractorIsOfficer))
    );
    assert_eq!(s.token.balance(&contractor), 200);
}

#[test]
fn a_single_stage_is_an_ordinary_quote() {
    let s = setup(1);
    let (plain, _) = s.voting(100);
    assert_eq!(s.works.quote(&plain, &1).stages, s.stages(&[100]));
    s.works.vote(&plain, &1, &true);
    s.works.confirm_stage(&plain, &1);
    assert_eq!(s.status(plain), Status::Paid);

    let (staged, contractor) = s.approved_in_stages(&[100]);
    s.works.confirm_and_pay(&staged);
    assert_eq!(s.status(staged), Status::Paid);
    assert_eq!(s.token.balance(&contractor), 100);
}

#[test]
fn stages_must_be_positive_and_few() {
    let s = setup(1);
    let work = s.propose();
    let contractor = Address::generate(&s.env);
    let most = [1_i128; MAX_STAGES as usize];
    let too_many = [1_i128; MAX_STAGES as usize + 1];
    for (amounts, error) in [
        (&[][..], Error::InvalidStages),
        (&too_many[..], Error::InvalidStages),
        (&[100, 0][..], Error::InvalidAmount),
        (&[100, -50][..], Error::InvalidAmount),
        (&[i128::MAX, 1][..], Error::Overflow),
    ] {
        assert_eq!(
            s.works
                .try_add_staged_quote(&work, &contractor, &s.stages(amounts), &s.hash()),
            Err(Ok(error))
        );
    }
    s.works
        .add_staged_quote(&work, &contractor, &s.stages(&most), &s.hash());
}
