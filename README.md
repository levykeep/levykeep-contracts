<h1 align="center">Levykeep Contracts</h1>

<p align="center">Soroban contracts that lock an estate's repair reserve until its owners vote to spend it.</p>

<p align="center">
  <a href="https://github.com/levykeep/levykeep-contracts/actions/workflows/ci.yml"><img alt="CI" src="https://github.com/levykeep/levykeep-contracts/actions/workflows/ci.yml/badge.svg"></a>
  <a href="LICENSE"><img alt="License: MIT" src="https://img.shields.io/badge/license-MIT-blue"></a>
  <img alt="Network: testnet" src="https://img.shields.io/badge/network-testnet-blue">
</p>

<p align="center">
  <a href="https://levykeep.github.io/levykeep-web/">Live app</a> ·
  <a href="https://levykeep.github.io/levykeep-web/docs/introduction/">Docs</a> ·
  <a href="https://levykeep.github.io/levykeep-web/docs/contracts/">Contract reference</a>
</p>

Residents pay service charges. Part of each payment goes to an operating balance that the manager can spend. The rest goes to a reserve that pays only for jobs the owners approve.

## Contracts

| Contract | Owns | Testnet address |
| --- | --- | --- |
| [`registry`](contracts/registry) | Estates, units and their share of the charge, owners, and recovery of units with lost keys | [`CDJVEF…2BIC`](https://stellar.expert/explorer/testnet/contract/CDJVEF7DUAK4ACGMGDG3WSXKISA5PQYWV5BB5TLO3EGLGEGPJ3VU2BIC) |
| [`fund`](contracts/fund) | Charges, the split and both balances | [`CCSPFI…J5EH`](https://stellar.expert/explorer/testnet/contract/CCSPFI527FX3SLKLWU6B2FEQB72QCSAOSEAVAJWFEEGMCS4BIQSGJ5EH) |
| [`works`](contracts/works) | Quotes, votes, and reserve payments in full or in stages | [`CA47KI…M5CG`](https://stellar.expert/explorer/testnet/contract/CA47KIN3WPW3CYZFNIP3TCARL4KOPDLR6PGMVE7KGFDCMFWKPYRVM5CG) |

`fund` reads `registry`. `works` reads `registry` and is the only address that `fund` lets release the reserve. None of the contracts can be upgraded.

## Quick start

```bash
cargo test --workspace
stellar contract build --out-dir out
```

Deploy your own copy to testnet:

```bash
stellar keys generate levykeep-deployer --network testnet --fund
scripts/deploy.sh testnet levykeep-deployer
```

Run the whole flow with real testnet transactions. It takes about three minutes and checks the balances at the end:

```bash
scripts/demo.sh
```

## Related repositories

- [levykeep-web](https://github.com/levykeep/levykeep-web): website, TypeScript SDK and docs
- [levykeep-indexer](https://github.com/levykeep/levykeep-indexer): event history and read API

## Maintainers

| Maintainer | Contact |
| --- | --- |
| [@smog123](https://github.com/smog123) | GitHub issues |

## Contributing

Read [CONTRIBUTING.md](CONTRIBUTING.md), then pick an [open issue](https://github.com/levykeep/levykeep-contracts/issues).

<a href="https://github.com/levykeep/levykeep-contracts/graphs/contributors"><img alt="Contributors" src="https://contrib.rocks/image?repo=levykeep/levykeep-contracts"></a>

## License

[MIT](LICENSE). Testnet only and not audited. See [SECURITY.md](SECURITY.md).
