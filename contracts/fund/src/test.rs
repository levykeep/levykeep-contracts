extern crate std;

use super::*;
use levykeep_registry::{Registry, RegistryClient as RegistryTestClient};
use soroban_sdk::{
    testutils::{Address as _, Ledger, MockAuth, MockAuthInvoke},
    token::{StellarAssetClient, TokenClient},
    IntoVal, String,
};

const MONTH: u64 = 30 * 24 * 60 * 60;

pub(crate) struct Setup {
    pub env: Env,
    pub fund: FundContractClient<'static>,
    registry: RegistryTestClient<'static>,
    pub token: TokenClient<'static>,
    chair: Address,
    manager: Address,
    pub owner: Address,
    works: Address,
    pub estate: u64,
}

fn setup() -> Setup {
    setup_in(Env::default())
}

pub(crate) fn setup_in(env: Env) -> Setup {
    env.mock_all_auths();
    env.ledger().set_timestamp(1_000_000);
    let admin = Address::generate(&env);
    let chair = Address::generate(&env);
    let manager = Address::generate(&env);
    let owner = Address::generate(&env);
    let works = Address::generate(&env);

    let registry = RegistryTestClient::new(&env, &env.register(Registry, (MONTH,)));
    let estate = registry.create_estate(&chair, &manager, &String::from_str(&env, "Palm Court"));
    registry.add_unit(&estate, &String::from_str(&env, "A1"), &owner);
    registry.seal_units(&estate);

    let sac = env.register_stellar_asset_contract_v2(admin.clone());
    StellarAssetClient::new(&env, &sac.address()).mint(&owner, &1_000_000);
    let token = TokenClient::new(&env, &sac.address());

    let id = env.register(FundContract, (admin, registry.address.clone()));
    let fund = FundContractClient::new(&env, &id);
    fund.set_works(&works);
    fund.open_fund(&estate, &token.address, &2_000);
    Setup {
        env,
        fund,
        registry,
        token,
        chair,
        manager,
        owner,
        works,
        estate,
    }
}

pub(crate) fn hash(env: &Env) -> BytesN<32> {
    BytesN::from_array(env, &[7; 32])
}

#[test]
fn payment_is_split_and_held() {
    let s = setup();
    s.fund.pay(&s.owner, &s.estate, &1, &1_000);
    let f = s.fund.fund(&s.estate);
    assert_eq!((f.operating, f.reserve), (800, 200));
    assert_eq!(s.token.balance(&s.fund.address), 1_000);
}

#[test]
fn rounding_favours_the_reserve() {
    let s = setup();
    s.fund.pay(&s.owner, &s.estate, &1, &1);
    let f = s.fund.fund(&s.estate);
    assert_eq!((f.operating, f.reserve), (0, 1));
}

#[test]
fn manager_cannot_reach_the_reserve() {
    let s = setup();
    let vendor = Address::generate(&s.env);
    s.fund.pay(&s.owner, &s.estate, &1, &1_000);
    assert_eq!(
        s.fund
            .try_spend_operating(&s.estate, &vendor, &801, &hash(&s.env)),
        Err(Ok(Error::InsufficientOperating))
    );
    s.fund
        .spend_operating(&s.estate, &vendor, &800, &hash(&s.env));
    assert_eq!(s.token.balance(&vendor), 800);
    assert_eq!(s.fund.fund(&s.estate).reserve, 200);
}

#[test]
fn only_the_works_contract_releases_reserve() {
    let s = setup();
    s.fund.pay(&s.owner, &s.estate, &1, &1_000);
    for caller in [&s.chair, &s.manager, &s.owner] {
        let result = s
            .fund
            .mock_auths(&[MockAuth {
                address: caller,
                invoke: &MockAuthInvoke {
                    contract: &s.fund.address,
                    fn_name: "release_reserve",
                    args: (s.estate, caller.clone(), 100_i128).into_val(&s.env),
                    sub_invokes: &[],
                },
            }])
            .try_release_reserve(&s.estate, caller, &100);
        assert!(result.is_err());
    }
    assert_eq!(s.fund.fund(&s.estate).reserve, 200);
    s.env.mock_all_auths();
    assert_eq!(
        s.fund.try_release_reserve(&s.estate, &s.chair, &201),
        Err(Ok(Error::InsufficientReserve))
    );
    s.fund.release_reserve(&s.estate, &s.chair, &200);
    assert_eq!(s.env.auths()[0].0, s.works);
}

#[test]
fn works_contract_is_set_once() {
    let s = setup();
    assert_eq!(
        s.fund.try_set_works(&s.chair),
        Err(Ok(Error::WorksAlreadySet))
    );
    assert_eq!(s.fund.works(), Some(s.works));
}

#[test]
fn reserve_share_only_goes_up() {
    let s = setup();
    for bad in [1_999, 2_000, 10_001] {
        assert_eq!(
            s.fund.try_raise_reserve_share(&s.estate, &bad),
            Err(Ok(Error::InvalidReserveShare))
        );
    }
    s.fund.raise_reserve_share(&s.estate, &5_000);
    s.fund.pay(&s.owner, &s.estate, &1, &1_000);
    assert_eq!(s.fund.fund(&s.estate).reserve, 500);
}

#[test]
fn levy_accrues_each_period() {
    let s = setup();
    assert_eq!(s.fund.balance_due(&s.estate, &1), 0);
    s.fund.set_levy(&s.estate, &100, &MONTH);
    assert_eq!(s.fund.balance_due(&s.estate, &1), 100);
    s.env.ledger().with_mut(|l| l.timestamp += MONTH - 1);
    assert_eq!(s.fund.balance_due(&s.estate, &1), 100);
    s.env.ledger().with_mut(|l| l.timestamp += 1);
    assert_eq!(s.fund.balance_due(&s.estate, &1), 200);
    s.fund.pay(&s.owner, &s.estate, &1, &350);
    assert_eq!(s.fund.balance_due(&s.estate, &1), -150);
}

#[test]
fn changing_the_levy_never_bills_a_period_twice() {
    let s = setup();
    s.fund.set_levy(&s.estate, &100, &MONTH);
    s.env.ledger().with_mut(|l| l.timestamp += MONTH + 5);
    assert_eq!(s.fund.balance_due(&s.estate, &1), 200);
    s.fund.set_levy(&s.estate, &300, &MONTH);
    assert_eq!(s.fund.balance_due(&s.estate, &1), 200);
    s.fund.set_levy(&s.estate, &500, &MONTH);
    assert_eq!(s.fund.balance_due(&s.estate, &1), 200);
    s.env.ledger().with_mut(|l| l.timestamp += MONTH - 5);
    assert_eq!(s.fund.balance_due(&s.estate, &1), 700);
}

#[test]
fn rejects_bad_input() {
    let s = setup();
    assert_eq!(
        s.fund.try_pay(&s.owner, &s.estate, &1, &0),
        Err(Ok(Error::InvalidAmount))
    );
    assert!(s.fund.try_pay(&s.owner, &s.estate, &2, &10).is_err());
    assert_eq!(
        s.fund.try_set_levy(&s.estate, &100, &0),
        Err(Ok(Error::InvalidPeriod))
    );
    assert_eq!(
        s.fund.try_open_fund(&s.estate, &s.token.address, &2_000),
        Err(Ok(Error::FundExists))
    );
    assert_eq!(s.fund.try_fund(&99), Err(Ok(Error::FundNotFound)));
}

#[test]
fn unsealed_estate_cannot_open_a_fund() {
    let s = setup();
    let id = s
        .registry
        .create_estate(&s.chair, &s.manager, &String::from_str(&s.env, "Elm"));
    assert_eq!(
        s.fund.try_open_fund(&id, &s.token.address, &2_000),
        Err(Ok(Error::EstateNotSealed))
    );
}

#[test]
fn estates_do_not_share_balances() {
    let s = setup();
    let id = s
        .registry
        .create_estate(&s.chair, &s.manager, &String::from_str(&s.env, "Elm"));
    s.registry
        .add_unit(&id, &String::from_str(&s.env, "B1"), &s.owner);
    s.registry.seal_units(&id);
    s.fund.open_fund(&id, &s.token.address, &1_000);
    s.fund.pay(&s.owner, &s.estate, &1, &1_000);
    assert_eq!(
        s.fund
            .try_spend_operating(&id, &s.manager, &1, &hash(&s.env)),
        Err(Ok(Error::InsufficientOperating))
    );
}

/// A sealed estate with a fund and one unit for each weight.
fn weighted_estate(s: &Setup, weights: &[u32]) -> u64 {
    let id = s
        .registry
        .create_estate(&s.chair, &s.manager, &String::from_str(&s.env, "Elm"));
    for weight in weights {
        let unit = s
            .registry
            .add_unit(&id, &String::from_str(&s.env, "unit"), &s.owner);
        s.registry.set_weight(&id, &unit, weight);
    }
    s.registry.seal_units(&id);
    s.fund.open_fund(&id, &s.token.address, &2_000);
    id
}

#[test]
fn units_owe_their_share_of_the_charge() {
    let s = setup();
    let id = weighted_estate(&s, &[5_000, 10_000, 25_000]);
    let due = || [1, 2, 3].map(|unit| s.fund.balance_due(&id, &unit));
    assert_eq!(due(), [0, 0, 0]);
    s.fund.set_levy(&id, &100, &MONTH);
    assert_eq!(due(), [50, 100, 250]);
    s.env.ledger().with_mut(|l| l.timestamp += MONTH);
    assert_eq!(due(), [100, 200, 500]);
    s.fund.pay(&s.owner, &id, &3, &600);
    assert_eq!(due(), [100, 200, -100]);
}

#[test]
fn changing_the_levy_never_bills_a_weighted_period_twice() {
    let s = setup();
    let id = weighted_estate(&s, &[5_000, 15_000]);
    let due = || [1, 2].map(|unit| s.fund.balance_due(&id, &unit));
    s.fund.set_levy(&id, &100, &MONTH);
    s.env.ledger().with_mut(|l| l.timestamp += MONTH + 5);
    assert_eq!(due(), [100, 300]);
    s.fund.set_levy(&id, &300, &MONTH);
    s.fund.set_levy(&id, &500, &MONTH);
    assert_eq!(due(), [100, 300]);
    s.env.ledger().with_mut(|l| l.timestamp += MONTH - 5);
    assert_eq!(due(), [350, 1_050]);
}

#[test]
fn rounding_does_not_build_up_over_time() {
    let s = setup();
    // A third of a charge of 1 rounds up, but only once for the whole total.
    let id = weighted_estate(&s, &[3_333]);
    s.fund.set_levy(&id, &1, &MONTH);
    assert_eq!(s.fund.balance_due(&id, &1), 1);
    s.env.ledger().with_mut(|l| l.timestamp += MONTH * 9_999);
    assert_eq!(s.fund.balance_due(&id, &1), 3_333);
}

#[test]
fn weighted_charges_round_up_by_less_than_one() {
    for charge in [0_i128, 1, 9_999, 10_000, 10_001, 123_456_789] {
        for weight in [1_u32, 3_333, 9_999, 10_000, 10_001, 1_000_000] {
            let exact = charge * i128::from(weight);
            let owed = weighted(charge, weight).unwrap() * BPS;
            assert!(owed >= exact && owed < exact + BPS, "{charge} at {weight}");
        }
        assert_eq!(weighted(charge, 10_000), Ok(charge));
    }
    // Full weight never narrows the range that worked before weights existed.
    assert_eq!(weighted(i128::MAX, 10_000), Ok(i128::MAX));
    assert_eq!(weighted(i128::MAX, 10_001), Err(Error::Overflow));
}
