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
| [`registry`](contracts/registry) | Estates, units and owners | [`CB7QF5…JSV2`](https://stellar.expert/explorer/testnet/contract/CB7QF5Q6CB5PAKBSARFSPPFDIW7WMSJDLJK3LTX5EYONKASP3DLCJSV2) |
| [`fund`](contracts/fund) | Charges, the split and both balances | [`CCHDV6…HQPX`](https://stellar.expert/explorer/testnet/contract/CCHDV6ZQPQVZITQISTAATMV3YJVFFPSXFGHNX6XJVI7ASSXMVPTAHQPX) |
| [`works`](contracts/works) | Quotes, votes and reserve payments | [`CCWKX4…2XFIS`](https://stellar.expert/explorer/testnet/contract/CCWKX4R7NDV2FTJYUIT3SSXACIE5EJ7PMQLCKXHA2FP35OVQSEV2XFIS) |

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
