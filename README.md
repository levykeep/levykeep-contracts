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
| [`registry`](contracts/registry) | Estates, units and their share of the charge, owners, and recovery of units with lost keys | [`CDHPQ6…HXUV`](https://stellar.expert/explorer/testnet/contract/CDHPQ6NSROU5P3I2X7RDRQDXOYFY3ACQFCVXASDKVOW3DV64VNV6HXUV) |
| [`fund`](contracts/fund) | Charges, the split and both balances | [`CD2WKB…BTJ7`](https://stellar.expert/explorer/testnet/contract/CD2WKBOV24UJMFWI5E6TC7JXQP5N3KOLGO4P7XWN6CIIK2RMDB3LBTJ7) |
| [`works`](contracts/works) | Quotes, votes, and reserve payments in full or in stages | [`CB3TZT…2JFF`](https://stellar.expert/explorer/testnet/contract/CB3TZTFJIGX4KUIEGU6EUSQPWOOEQ7TESCPI733A6G7QIPOSHDXD2JFF) |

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
