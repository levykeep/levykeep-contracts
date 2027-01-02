//! Checks the payment split and the recorded balances on random input.
extern crate std;

use super::{
    test::{hash, setup_in},
    *,
};
use proptest::{collection::vec, prelude::*};
use soroban_sdk::testutils::{Address as _, EnvTestConfig};

#[derive(Clone, Debug)]
enum Step {
    Pay(i128),
    Spend(i128),
    Release(i128),
    RaiseShare(u32),
}

/// Includes steps the contract must refuse: the owner starts with 1,000,000.
fn step() -> impl Strategy<Value = Step> {
    prop_oneof![
        4 => (-5_i128..400_000).prop_map(Step::Pay),
        2 => (-5_i128..200_000).prop_map(Step::Spend),
        2 => (-5_i128..200_000).prop_map(Step::Release),
        1 => (0_u32..11_000).prop_map(Step::RaiseShare),
    ]
}

/// Mixes small amounts, where rounding matters, with the whole range.
fn amount() -> impl Strategy<Value = i128> {
    prop_oneof![
        1_i128..100_000,
        1_i128..=i128::MAX / BPS - 1,
        1_i128..=i128::MAX
    ]
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(10_000))]

    #[test]
    fn split_keeps_every_unit_and_rounds_up(amount in amount(), bps in 1_u32..=10_000) {
        match split(amount, bps) {
            Ok((operating, reserve)) => {
                prop_assert_eq!(operating + reserve, amount);
                prop_assert!(operating >= 0);
                let exact = amount * i128::from(bps);
                prop_assert!(reserve * BPS >= exact);
                prop_assert!((reserve - 1) * BPS < exact);
            }
            // Only amounts near the top of the range are refused.
            Err(error) => {
                prop_assert_eq!(error, Error::Overflow);
                prop_assert!(amount > i128::MAX / BPS - 1);
            }
        }
    }
}

proptest! {
    #![proptest_config(ProptestConfig::with_cases(64))]

    #[test]
    fn recorded_balances_match_the_token_balance(steps in vec(step(), 1..25)) {
        let s = setup_in(Env::new_with_config(EnvTestConfig {
            capture_snapshot_at_drop: false,
        }));
        let vendor = Address::generate(&s.env);
        for step in steps {
            let before = s.fund.fund(&s.estate);
            let done = match step {
                Step::Pay(n) => s.fund.try_pay(&s.owner, &s.estate, &1, &n).is_ok(),
                Step::Spend(n) => s
                    .fund
                    .try_spend_operating(&s.estate, &vendor, &n, &hash(&s.env))
                    .is_ok(),
                Step::Release(n) => s.fund.try_release_reserve(&s.estate, &vendor, &n).is_ok(),
                Step::RaiseShare(bps) => s.fund.try_raise_reserve_share(&s.estate, &bps).is_ok(),
            };
            let after = s.fund.fund(&s.estate);
            prop_assert!(after.operating >= 0 && after.reserve >= 0);
            prop_assert_eq!(after.operating + after.reserve, s.token.balance(&s.fund.address));
            if !done {
                prop_assert_eq!(&after, &before);
            }
            if let Step::Spend(_) = step {
                prop_assert_eq!(after.reserve, before.reserve);
            }
        }
    }
}
