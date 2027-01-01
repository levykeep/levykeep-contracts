extern crate std;

use super::*;
use soroban_sdk::{
    testutils::{Address as _, MockAuth, MockAuthInvoke},
    IntoVal,
};

struct Setup {
    env: Env,
    client: RegistryClient<'static>,
    chair: Address,
    manager: Address,
}

fn setup() -> Setup {
    let env = Env::default();
    env.mock_all_auths();
    let client = RegistryClient::new(&env, &env.register(Registry, ()));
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
