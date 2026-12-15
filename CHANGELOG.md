# Changelog

## [1.2.0](https://github.com/AzerChakir/MOFAAM-App/compare/mofaam-v1.1.0...mofaam-v1.2.0) (2026-12-15)


### Features

* **app:** add the Flutter app with focus, blocklists and statistics ([2a48ec7](https://github.com/AzerChakir/MOFAAM-App/commit/2a48ec7d5e565bf76830dc54f8237e0bb82c74d2679c63724da3d61c1b32692a))
* **app:** add the Flutter app with focus, blocklists and statistics ([865887f](https://github.com/AzerChakir/MOFAAM-App/commit/865887fb9f8071bad44d67f2854bc85957481e78c10a8245b4bca0289c70fe3b))
* **linux:** add blocklist, rule and stats requests for the app ([7e3ec60](https://github.com/AzerChakir/MOFAAM-App/commit/7e3ec600d4dbf11ac6900ce6a890dab0ced96426a5571aec68465d2f623d7e51))
* **linux:** add blocklist, rule and stats requests for the app ([c4a3883](https://github.com/AzerChakir/MOFAAM-App/commit/c4a38838544630068da220f94ee26f2ed42b88dd25a1afb406692d06fb11f7bf))
* **linux:** package MOFAAM as a .deb ([3b646c5](https://github.com/AzerChakir/MOFAAM-App/commit/3b646c5ef3021cb8f063c0227a1826ba85a370cadd560c7e246051fc929b6f9c))
* **linux:** package MOFAAM as a .deb ([b2409ed](https://github.com/AzerChakir/MOFAAM-App/commit/b2409ed837e6de65d5fb47a6e222e820e3f267117b18a80bc68f0ed75317972e))


### Bug Fixes

* **app:** accept Dart 3.13 and newer ([58e98d8](https://github.com/AzerChakir/MOFAAM-App/commit/58e98d8dd3092e527a868bc559dcabd630e8751e7a69d2682762ffde6ac48111))
* **app:** accept Dart 3.13 and newer so slightly older Flutter installs work ([0a21c2b](https://github.com/AzerChakir/MOFAAM-App/commit/0a21c2b9d54e7326db1cbcf83e11dfbf34a9abae2fa605339e8d6efa1a51f9f4))

## [1.1.0](https://github.com/AzerChakir/MOFAAM-App/compare/mofaam-v1.0.0...mofaam-v1.1.0) (2026-12-14)


### Features

* **core:** block search engines without SafeSearch while adult is on ([261d9a2](https://github.com/AzerChakir/MOFAAM-App/commit/261d9a29b0d83d21067179686c04b662690a83bbb322e6b99f5da498e602dc64))
* **core:** block search engines without SafeSearch while adult is on ([8d60b3a](https://github.com/AzerChakir/MOFAAM-App/commit/8d60b3a82cd37bf38b41f0830b8e140d4b7687c02f843364fa4129cd02e6c64b))

## 1.0.0 (2026-12-11)


### Features

* **core:** add categories, SafeSearch, DoH list and IP learner ([34c8c77](https://github.com/AzerChakir/MOFAAM-App/commit/34c8c77ada216ea53c0a78846ed5849709662a9d75a63d9f8febfdc4cc13c772))
* **core:** add DNS verdict, domain validation and block_domains param ([c1034a8](https://github.com/AzerChakir/MOFAAM-App/commit/c1034a873c150f7cc334e9533f2b919e299d80cb3da45f1f100587bd783e989e))
* **core:** add domain, evaluator, session lock levels and SQLite storage ([421cf33](https://github.com/AzerChakir/MOFAAM-App/commit/421cf33b44bcd5d0a9cbb4baff2cd68b0ebcade62972f0c7bbdfdbb9d27229ce))
* **linux:** add DNS filter and owned nftables redirect to mofaamd ([390811f](https://github.com/AzerChakir/MOFAAM-App/commit/390811ffda294ad084eb4c4678cc2987ebc3831522cf2b81ed313071bb004467))
* **linux:** add mofaamd daemon with socket IPC, mofaamctl CLI and recovery command ([9cc6fac](https://github.com/AzerChakir/MOFAAM-App/commit/9cc6fac921e972694c3aa930177f4a4be46dd3bbb5f99da9531c159b511baf91))
* **linux:** category blocklists, SafeSearch and IP blocking (M3) ([cffa9ec](https://github.com/AzerChakir/MOFAAM-App/commit/cffa9ec3c6b832832d7ceea408f0c1a9254e1e9b742e6e3ca165ba9d8e1a26a3))
* **linux:** enforce categories, SafeSearch, DoH and blocked-site IP sets ([c42d265](https://github.com/AzerChakir/MOFAAM-App/commit/c42d265af04fcb8e26f9832f68163d254d2506d413e56216b8b44d13b7283544))


### Bug Fixes

* **core:** store schema version as i64 for rusqlite 0.43 ([d803e40](https://github.com/AzerChakir/MOFAAM-App/commit/d803e4062eb4631aabb4f5d3523c513c71fea4d17778a2fd9579c40c2f24ed58))
