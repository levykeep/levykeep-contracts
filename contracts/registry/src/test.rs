extern crate std;

use super::*;
use soroban_sdk::{
    testutils::{Address as _, Events as _, Ledger, MockAuth, MockAuthInvoke},
    Event as _, IntoVal,
};

/// Waiting period for recoveries in these tests, in seconds.
const WAIT: u64 = 1_000;

struct Setup {
    env: Env,
    client: RegistryClient<'static>,
    chair: Address,
    manager: Address,
}

fn setup() -> Setup {
    let env = Env::default();
    env.mock_all_auths();
    let client = RegistryClient::new(&env, &env.register(Registry, (WAIT,)));
    let chair = Address::generate(&env);
    let manager = Address::generate(&env);
    Setup {
        env,
        client,
        chair,
        manager,
    }
}

impl Setup {
    fn text(&self, s: &str) -> String {
        String::from_str(&self.env, s)
    }
    fn estate(&self) -> u64 {
        self.client
            .create_estate(&self.chair, &self.manager, &self.text("Palm Court"))
    }
}

#[test]
fn creates_estates_with_increasing_ids() {
    let s = setup();
    assert_eq!(s.client.estate_count(), 0);
    assert_eq!(s.estate(), 1);
    assert_eq!(s.estate(), 2);
    assert_eq!(s.client.estate_count(), 2);
    let e = s.client.estate(&1);
    assert_eq!(e.chair, s.chair);
    assert_eq!(e.manager, s.manager);
    assert!(!e.sealed);
}

#[test]
fn chair_and_manager_must_differ() {
    let s = setup();
    assert_eq!(
        s.client
            .try_create_estate(&s.chair, &s.chair, &s.text("Palm Court")),
        Err(Ok(Error::ChairIsManager))
    );
    let id = s.estate();
    assert_eq!(
        s.client.try_set_manager(&id, &s.chair),
        Err(Ok(Error::ChairIsManager))
    );
}

#[test]
fn rejects_empty_and_oversized_text() {
    let s = setup();
    assert_eq!(
        s.client
            .try_create_estate(&s.chair, &s.manager, &s.text("")),
        Err(Ok(Error::InvalidText))
    );
    let id = s.estate();
    let long = "x".repeat(MAX_TEXT_LEN as usize + 1);
    assert_eq!(
        s.client.try_add_unit(&id, &s.text(&long), &s.chair),
        Err(Ok(Error::InvalidText))
    );
}

#[test]
fn sealing_freezes_the_unit_list() {
    let s = setup();
    let id = s.estate();
    assert_eq!(s.client.try_seal_units(&id), Err(Ok(Error::NoUnits)));
    let owner = Address::generate(&s.env);
    assert_eq!(s.client.add_unit(&id, &s.text("A1"), &owner), 1);
    s.client.seal_units(&id);
    assert_eq!(
        s.client.try_add_unit(&id, &s.text("A2"), &owner),
        Err(Ok(Error::EstateSealed))
    );
    assert_eq!(s.client.try_seal_units(&id), Err(Ok(Error::EstateSealed)));
    assert_eq!(s.client.estate(&id).unit_count, 1);
}

#[test]
fn owner_transfers_unit_after_sealing() {
    let s = setup();
    let id = s.estate();
    let (a, b) = (Address::generate(&s.env), Address::generate(&s.env));
    let unit = s.client.add_unit(&id, &s.text("A1"), &a);
    s.client.seal_units(&id);
    s.client.transfer_unit(&id, &unit, &b);
    assert_eq!(s.client.unit(&id, &unit).owner, b);
}

#[test]
fn chair_cannot_transfer_someone_elses_unit() {
    let s = setup();
    let id = s.estate();
    let owner = Address::generate(&s.env);
    let unit = s.client.add_unit(&id, &s.text("A1"), &owner);
    let result = s
        .client
        .mock_auths(&[MockAuth {
            address: &s.chair,
            invoke: &MockAuthInvoke {
                contract: &s.client.address,
                fn_name: "transfer_unit",
                args: (id, unit, s.chair.clone()).into_val(&s.env),
                sub_invokes: &[],
            },
        }])
        .try_transfer_unit(&id, &unit, &s.chair);
    assert!(result.is_err());
    assert_eq!(s.client.unit(&id, &unit).owner, owner);
}

#[test]
fn manager_cannot_appoint_a_successor() {
    let s = setup();
    let id = s.estate();
    let next = Address::generate(&s.env);
    let result = s
        .client
        .mock_auths(&[MockAuth {
            address: &s.manager,
            invoke: &MockAuthInvoke {
                contract: &s.client.address,
                fn_name: "set_manager",
                args: (id, next.clone()).into_val(&s.env),
                sub_invokes: &[],
            },
        }])
        .try_set_manager(&id, &next);
    assert!(result.is_err());
    s.env.mock_all_auths();
    s.client.set_manager(&id, &next);
    assert_eq!(s.client.estate(&id).manager, next);
}

#[test]
fn unknown_ids_are_reported() {
    let s = setup();
    assert_eq!(s.client.try_estate(&9), Err(Ok(Error::EstateNotFound)));
    let id = s.estate();
    assert_eq!(s.client.try_unit(&id, &1), Err(Ok(Error::UnitNotFound)));
}

impl Setup {
    fn wait(&self, secs: u64) {
        self.env.ledger().with_mut(|l| l.timestamp += secs);
    }
    /// Whether a call signed only by `signer` goes through.
    fn signed<T: IntoVal<Env, soroban_sdk::Vec<soroban_sdk::Val>>>(
        &self,
        signer: &Address,
        fn_name: &str,
        args: T,
    ) -> bool {
        let args = args.into_val(&self.env);
        self.env.mock_auths(&[MockAuth {
            address: signer,
            invoke: &MockAuthInvoke {
                contract: &self.client.address,
                fn_name,
                args: args.clone(),
                sub_invokes: &[],
            },
        }]);
        let result = self
            .env
            .try_invoke_contract::<(), soroban_sdk::Error>(
                &self.client.address,
                &soroban_sdk::Symbol::new(&self.env, fn_name),
                args,
            )
            .is_ok();
        self.env.mock_all_auths();
        result
    }
}

/// A sealed estate with one generated owner per unit.
fn sealed(s: &Setup, units: u32) -> (u64, std::vec::Vec<Address>) {
    let id = s.estate();
    let owners: std::vec::Vec<Address> = (0..units).map(|_| Address::generate(&s.env)).collect();
    for owner in &owners {
        s.client.add_unit(&id, &s.text("unit"), owner);
    }
    s.client.seal_units(&id);
    (id, owners)
}

#[test]
fn a_majority_replaces_the_chair_without_the_old_one() {
    let s = setup();
    let (id, owners) = sealed(&s, 3);
    let next = Address::generate(&s.env);
    for unit in [1_u32, 2] {
        assert_eq!(s.client.estate(&id).chair, s.chair);
        s.client
            .mock_auths(&[MockAuth {
                address: &owners[unit as usize - 1],
                invoke: &MockAuthInvoke {
                    contract: &s.client.address,
                    fn_name: "vote_chair",
                    args: (id, unit, next.clone()).into_val(&s.env),
                    sub_invokes: &[],
                },
            }])
            .vote_chair(&id, &unit, &next);
    }
    assert_eq!(s.client.estate(&id).chair, next);
    // The term is over, so old ballots are gone.
    assert_eq!(s.client.chair_vote_of(&id, &1), None);
}

#[test]
fn half_the_units_cannot_replace_the_chair() {
    let s = setup();
    let (id, _) = sealed(&s, 4);
    let next = Address::generate(&s.env);
    s.client.vote_chair(&id, &1, &next);
    s.client.vote_chair(&id, &2, &next);
    // Voting again for the same person must not count twice.
    s.client.vote_chair(&id, &2, &next);
    assert_eq!(s.client.estate(&id).chair, s.chair);
}

#[test]
fn switching_moves_the_vote() {
    let s = setup();
    let (id, _) = sealed(&s, 3);
    let (a, b) = (Address::generate(&s.env), Address::generate(&s.env));
    s.client.vote_chair(&id, &1, &a);
    s.client.vote_chair(&id, &1, &b);
    assert_eq!(s.client.chair_vote_of(&id, &1), Some(b.clone()));
    s.client.vote_chair(&id, &2, &a);
    assert_eq!(s.client.estate(&id).chair, s.chair);
    s.client.vote_chair(&id, &3, &b);
    assert_eq!(s.client.estate(&id).chair, b);
}

#[test]
fn a_sold_unit_still_has_one_chair_vote() {
    let s = setup();
    let (id, _) = sealed(&s, 3);
    let next = Address::generate(&s.env);
    s.client.vote_chair(&id, &1, &next);
    s.client.transfer_unit(&id, &1, &Address::generate(&s.env));
    s.client.vote_chair(&id, &1, &next);
    assert_eq!(s.client.estate(&id).chair, s.chair);
}

#[test]
fn old_ballots_do_not_carry_into_the_next_term() {
    let s = setup();
    let (id, _) = sealed(&s, 3);
    let (a, b) = (Address::generate(&s.env), Address::generate(&s.env));
    s.client.vote_chair(&id, &1, &b);
    s.client.vote_chair(&id, &2, &a);
    s.client.vote_chair(&id, &3, &a);
    assert_eq!(s.client.estate(&id).chair, a);
    s.client.vote_chair(&id, &2, &b);
    assert_eq!(s.client.estate(&id).chair, a);
}

#[test]
fn chair_votes_are_refused_when_they_make_no_sense() {
    let s = setup();
    let open = s.estate();
    let owner = Address::generate(&s.env);
    s.client.add_unit(&open, &s.text("A1"), &owner);
    assert_eq!(
        s.client.try_vote_chair(&open, &1, &owner),
        Err(Ok(Error::EstateNotSealed))
    );
    let (id, _) = sealed(&s, 1);
    assert_eq!(
        s.client.try_vote_chair(&id, &1, &s.manager),
        Err(Ok(Error::ChairIsManager))
    );
    assert_eq!(
        s.client.try_vote_chair(&id, &1, &s.chair),
        Err(Ok(Error::AlreadyChair))
    );
    let outsider = Address::generate(&s.env);
    let result = s
        .client
        .mock_auths(&[MockAuth {
            address: &outsider,
            invoke: &MockAuthInvoke {
                contract: &s.client.address,
                fn_name: "vote_chair",
                args: (id, 1_u32, outsider.clone()).into_val(&s.env),
                sub_invokes: &[],
            },
        }])
        .try_vote_chair(&id, &1, &outsider);
    assert!(result.is_err());
}

#[test]
fn a_lost_unit_moves_without_the_old_key() {
    let s = setup();
    let (id, owners) = sealed(&s, 3);
    let new = Address::generate(&s.env);
    assert!(s.signed(&s.chair, "request_recovery", (id, 2_u32, new.clone())));
    let ready_at = s.env.ledger().timestamp() + WAIT;
    assert_eq!(
        s.client.recovery_of(&id),
        Some(Recovery {
            unit_id: 2,
            new_owner: new.clone(),
            ready_at
        })
    );
    s.wait(WAIT);
    assert!(s.signed(&new, "complete_recovery", (id,)));
    assert_eq!(s.client.unit(&id, &2).owner, new);
    assert_eq!(s.client.unit(&id, &1).owner, owners[0]);
    assert_eq!(s.client.recovery_of(&id), None);
    // The unit votes again, and the old key no longer counts.
    let next = Address::generate(&s.env);
    assert!(!s.signed(&owners[1], "vote_chair", (id, 2_u32, next.clone())));
    assert!(s.signed(&new, "vote_chair", (id, 2_u32, next)));
}

#[test]
fn a_recovery_cannot_be_rushed() {
    let s = setup();
    let (id, owners) = sealed(&s, 1);
    s.client
        .request_recovery(&id, &1, &Address::generate(&s.env));
    s.wait(WAIT - 1);
    assert_eq!(
        s.client.try_complete_recovery(&id),
        Err(Ok(Error::RecoveryTooEarly))
    );
    assert_eq!(s.client.unit(&id, &1).owner, owners[0]);
    s.wait(1);
    s.client.complete_recovery(&id);
    assert_eq!(
        s.client.try_complete_recovery(&id),
        Err(Ok(Error::NoRecovery))
    );
}

#[test]
fn only_the_right_people_sign_each_step() {
    let s = setup();
    let (id, owners) = sealed(&s, 2);
    let new = Address::generate(&s.env);
    for signer in [&s.manager, &owners[0], &owners[1], &new] {
        assert!(!s.signed(signer, "request_recovery", (id, 1_u32, new.clone())));
    }
    s.client.request_recovery(&id, &1, &new);

    for signer in [&s.manager, &owners[1], &new] {
        assert!(!s.signed(signer, "stop_recovery", (id, signer.clone())));
        assert_eq!(
            s.client.try_stop_recovery(&id, signer),
            Err(Ok(Error::CannotStopRecovery))
        );
    }
    // Naming the owner does not help without the owner's signature.
    assert!(!s.signed(&new, "stop_recovery", (id, owners[0].clone())));

    s.wait(WAIT);
    for signer in [&s.chair, &s.manager, &owners[0], &owners[1]] {
        assert!(!s.signed(signer, "complete_recovery", (id,)));
    }
    assert!(s.signed(&new, "complete_recovery", (id,)));
}

#[test]
fn the_owner_stops_a_recovery_even_after_the_wait() {
    let s = setup();
    let (id, owners) = sealed(&s, 1);
    s.client
        .request_recovery(&id, &1, &Address::generate(&s.env));
    s.wait(WAIT * 2);
    assert!(s.signed(&owners[0], "stop_recovery", (id, owners[0].clone())));
    assert_eq!(
        s.client.try_complete_recovery(&id),
        Err(Ok(Error::NoRecovery))
    );
    assert_eq!(s.client.unit(&id, &1).owner, owners[0]);
}

#[test]
fn a_new_chair_can_stop_the_old_ones_recovery() {
    let s = setup();
    let (id, _) = sealed(&s, 1);
    s.client
        .request_recovery(&id, &1, &Address::generate(&s.env));
    let next = Address::generate(&s.env);
    s.client.vote_chair(&id, &1, &next);
    assert!(!s.signed(&s.chair, "stop_recovery", (id, s.chair.clone())));
    assert!(s.signed(&next, "stop_recovery", (id, next.clone())));
    assert_eq!(s.client.recovery_of(&id), None);
}

#[test]
fn transferring_a_unit_stops_its_recovery_only() {
    let s = setup();
    let (id, _) = sealed(&s, 2);
    let (buyer, new) = (Address::generate(&s.env), Address::generate(&s.env));
    s.client.request_recovery(&id, &1, &new);
    s.client.transfer_unit(&id, &2, &buyer);
    assert!(s.client.recovery_of(&id).is_some());
    s.client.transfer_unit(&id, &1, &buyer);
    assert_eq!(s.client.recovery_of(&id), None);
    s.wait(WAIT);
    assert_eq!(
        s.client.try_complete_recovery(&id),
        Err(Ok(Error::NoRecovery))
    );
    assert_eq!(s.client.unit(&id, &1).owner, buyer);
}

#[test]
fn an_estate_recovers_one_unit_at_a_time() {
    let s = setup();
    let (id, _) = sealed(&s, 2);
    let (other, _) = sealed(&s, 1);
    let new = Address::generate(&s.env);
    s.client.request_recovery(&id, &1, &new);
    for unit in [1, 2] {
        assert_eq!(
            s.client.try_request_recovery(&id, &unit, &new),
            Err(Ok(Error::RecoveryPending))
        );
    }
    s.client.request_recovery(&other, &1, &new);
    s.client.stop_recovery(&id, &s.chair);
    // A new request starts a new waiting period.
    s.wait(WAIT / 2);
    s.client.request_recovery(&id, &2, &new);
    s.wait(WAIT / 2);
    assert_eq!(
        s.client.try_complete_recovery(&id),
        Err(Ok(Error::RecoveryTooEarly))
    );
}

#[test]
fn recovery_requests_are_checked() {
    let s = setup();
    let (id, owners) = sealed(&s, 1);
    assert_eq!(
        s.client.try_request_recovery(&id, &1, &owners[0]),
        Err(Ok(Error::AlreadyOwner))
    );
    assert_eq!(
        s.client.try_request_recovery(&id, &2, &owners[0]),
        Err(Ok(Error::UnitNotFound))
    );
    assert_eq!(
        s.client.try_stop_recovery(&id, &owners[0]),
        Err(Ok(Error::NoRecovery))
    );
    assert_eq!(s.client.recovery_secs(), WAIT);
}

#[test]
fn every_recovery_step_emits_an_event() {
    let s = setup();
    let (id, owners) = sealed(&s, 1);
    let new = Address::generate(&s.env);
    let contract = &s.client.address;
    let ready_at = s.env.ledger().timestamp() + WAIT;
    let requested = RecoveryRequested {
        estate_id: id,
        unit_id: 1,
        new_owner: new.clone(),
        ready_at,
    };
    s.client.request_recovery(&id, &1, &new);
    assert_eq!(s.env.events().all(), [requested.to_xdr(&s.env, contract)]);

    let stopped = RecoveryStopped {
        estate_id: id,
        unit_id: 1,
        by: owners[0].clone(),
    };
    s.client.stop_recovery(&id, &owners[0]);
    assert_eq!(s.env.events().all(), [stopped.to_xdr(&s.env, contract)]);

    s.client.request_recovery(&id, &1, &new);
    s.wait(WAIT);
    let recovered = UnitRecovered {
        estate_id: id,
        unit_id: 1,
        from: owners[0].clone(),
        to: new,
    };
    s.client.complete_recovery(&id);
    assert_eq!(s.env.events().all(), [recovered.to_xdr(&s.env, contract)]);
}

#[test]
fn the_chair_sets_weights_before_sealing() {
    let s = setup();
    let id = s.estate();
    let owner = Address::generate(&s.env);
    s.client.add_unit(&id, &s.text("Studio"), &owner);
    s.client.add_unit(&id, &s.text("Penthouse"), &owner);
    assert_eq!(s.client.unit(&id, &1).weight, FULL_WEIGHT);
    for signer in [&s.manager, &owner] {
        assert!(!s.signed(signer, "set_weight", (id, 2_u32, 25_000_u32)));
    }
    assert!(s.signed(&s.chair, "set_weight", (id, 2_u32, 25_000_u32)));
    assert_eq!(s.client.unit(&id, &1).weight, FULL_WEIGHT);
    assert_eq!(s.client.unit(&id, &2).weight, 25_000);

    for bad in [0, MAX_WEIGHT + 1] {
        assert_eq!(
            s.client.try_set_weight(&id, &1, &bad),
            Err(Ok(Error::InvalidWeight))
        );
    }
    assert_eq!(
        s.client.try_set_weight(&id, &3, &1),
        Err(Ok(Error::UnitNotFound))
    );
    s.client.seal_units(&id);
    assert_eq!(
        s.client.try_set_weight(&id, &2, &1),
        Err(Ok(Error::EstateSealed))
    );
}

#[test]
fn a_weight_stays_with_the_unit_and_does_not_add_votes() {
    let s = setup();
    let id = s.estate();
    for _ in 0..3 {
        s.client
            .add_unit(&id, &s.text("unit"), &Address::generate(&s.env));
    }
    s.client.set_weight(&id, &1, &MAX_WEIGHT);
    s.client.seal_units(&id);
    let new = Address::generate(&s.env);
    s.client.transfer_unit(&id, &1, &new);
    assert_eq!(s.client.unit(&id, &1).weight, MAX_WEIGHT);
    s.client
        .request_recovery(&id, &1, &Address::generate(&s.env));
    s.wait(WAIT);
    s.client.complete_recovery(&id);
    assert_eq!(s.client.unit(&id, &1).weight, MAX_WEIGHT);
    s.client.vote_chair(&id, &1, &new);
    assert_eq!(s.client.estate(&id).chair, s.chair);
}

#[test]
fn setting_a_weight_emits_an_event() {
    let s = setup();
    let id = s.estate();
    s.client
        .add_unit(&id, &s.text("A1"), &Address::generate(&s.env));
    s.client.set_weight(&id, &1, &15_000);
    let set = WeightSet {
        estate_id: id,
        unit_id: 1,
        weight: 15_000,
    };
    assert_eq!(
        s.env.events().all(),
        [set.to_xdr(&s.env, &s.client.address)]
    );
}
