# Changelog

## [0.12.0](https://github.com/mtandersson/control-room/compare/v0.11.0...v0.12.0) (2027-01-02)


### New features

* center historical normal ranges on selected dates ([2ddbe5c](https://github.com/mtandersson/control-room/commit/2ddbe5c2f5974250808ccf9182cbc42508ccc195)), refs [#459](https://github.com/mtandersson/control-room/issues/459)
* emphasize the middle half of normal power ranges ([6c72fbb](https://github.com/mtandersson/control-room/commit/6c72fbbe8c304cc721ec7d03f4718179bd3f6191))

## [0.11.0](https://github.com/mtandersson/control-room/compare/v0.10.0...v0.11.0) (2027-01-02)


### New features

* compact scale choices and continuous map gradients ([4a2c8af](https://github.com/mtandersson/control-room/commit/4a2c8af3f4bf03578ae5350455994e8c84141bf7))
* **data:** collect ECB SEK per euro reference rates ([be3eed6](https://github.com/mtandersson/control-room/commit/be3eed6cdbf83b18b690331489079197d6efa07b))
* show preliminary normals from recent comparable days ([03ac672](https://github.com/mtandersson/control-room/commit/03ac67249059fb6d22650f8fae9b0e8e973cf5df)), refs [#457](https://github.com/mtandersson/control-room/issues/457)
* show seasonal normal flow ranges in link history ([2d47e9e](https://github.com/mtandersson/control-room/commit/2d47e9ec06ece2af67875a3f7e74b2aac93f175a)), refs [#455](https://github.com/mtandersson/control-room/issues/455)
* **ui:** add searchable map zone picker ([ee459b9](https://github.com/mtandersson/control-room/commit/ee459b926dc110b4c7705bcf663ab13114467f79))
* **ui:** indicate pending normal production data ([fb83ff0](https://github.com/mtandersson/control-room/commit/fb83ff08f7d5e8899636244371834ab7efa09928))


### Bug fixes

* **ci:** install the Ubuntu 26.04 WebKit driver ([c3190fa](https://github.com/mtandersson/control-room/commit/c3190fa91fdd97393bf896c6055b435fd5324c7a))
* **data:** restore global sorting of stored observation history ([0707f9f](https://github.com/mtandersson/control-room/commit/0707f9fc173d5157bfabf467d87c960fdffb3770))
* **deps:** update dependency maplibre-gl to v6.23.0 ([7c17364](https://github.com/mtandersson/control-room/commit/7c17364661e54d0bd960dd1e0eb9e7ea6efa5d3c))
* **explorer:** retain session filters across dashboard views ([0d438c9](https://github.com/mtandersson/control-room/commit/0d438c937abf432a776ed8dc095376ab80de9d6a))
* persist direct Energinet rate-limit cooldowns ([ffb77a5](https://github.com/mtandersson/control-room/commit/ffb77a551ae62c3d32d2ed6bc27984c856e3c4f7))
* **ui:** add Control Room favicon ([8cffaaa](https://github.com/mtandersson/control-room/commit/8cffaaa4b115a23a52f229bd749e2e986b1d0a22))
* **ui:** browse all stored dates and persist explorer filters in links ([09cc01d](https://github.com/mtandersson/control-room/commit/09cc01d23eeb921b08159b4335c01ccdc7f67b26))
* **ui:** plot loaded explorer history and fit remaining table viewport ([d3900e7](https://github.com/mtandersson/control-room/commit/d3900e7f86755092328750aded0797b5b994d63f))
* **ui:** show all stored series before narrowing explorer filters ([d770f2f](https://github.com/mtandersson/control-room/commit/d770f2fe742f48298d74aa4626a775fac4bca44f))
* **ui:** show hourly flow value in whole euros ([a7d660c](https://github.com/mtandersson/control-room/commit/a7d660c902bb52048f8b53fd45d1ecaa7eb33ae5))


### Performance

* prune expired in-memory observation windows ([a43e4f1](https://github.com/mtandersson/control-room/commit/a43e4f1e0d02d96c4042179fb560244d544e2274))

## [0.10.0](https://github.com/mtandersson/control-room/compare/v0.9.0...v0.10.0) (2027-01-01)


### New features

* **coverage:** report durable historical backfill progress ([daa5dae](https://github.com/mtandersson/control-room/commit/daa5dae98e553bae29bcc5fe8e8d9fb9d328bb10))
* **ui:** centralize source metadata and simplify credits ([0f0ebd9](https://github.com/mtandersson/control-room/commit/0f0ebd99a0af9802bad41b6e57ab79c4737609de))


### Bug fixes

* **backfill:** prioritize recent history without starving deep collection ([88a7187](https://github.com/mtandersson/control-room/commit/88a7187ff61a75d8e93c62bb815f9f67fec522c5))
* **ci:** publish after the required gate despite skipped lanes ([43b14c6](https://github.com/mtandersson/control-room/commit/43b14c6c06a5567e6d7fb21e878c6dea497feae3))
* **data:** quarantine uncertain legacy Grid intervals with compatible provenance ([9a0d818](https://github.com/mtandersson/control-room/commit/9a0d818d4fc4393f75ccc01567e0f9982aec7b79))
* **db:** make offline inspection read-only and verify recovery ([05fb968](https://github.com/mtandersson/control-room/commit/05fb968e57273b6da094d2f77b538d6293c158f7))
* **deps:** remediate locked SQLite and generator security advisories ([7d3d267](https://github.com/mtandersson/control-room/commit/7d3d2670c7c06054f2ac490353f21f0e77d1279e))
* **health:** verify storage readiness and expose collector degradation ([d8d1a2a](https://github.com/mtandersson/control-room/commit/d8d1a2a8b195d6c6cb2c7615e1d6dcd6646961bc))
* **rights:** isolate unresolved provider eligibility ([90795ee](https://github.com/mtandersson/control-room/commit/90795eefdc3f78a3b668f2fff51f9e746bdb1b3e))
* **security:** verify owner-only HTTP boundary ([3686449](https://github.com/mtandersson/control-room/commit/36864491cd6798b831a730779901bf21e040fcf5))
* **ui:** keep map controls visible and consolidate historical time ([246e241](https://github.com/mtandersson/control-room/commit/246e241540ed6ab1f9602de5d0ed5ef45021b65f)), refs [#407](https://github.com/mtandersson/control-room/issues/407) [#408](https://github.com/mtandersson/control-room/issues/408)
* **ui:** preserve exact historical time in navigation URLs ([14c034b](https://github.com/mtandersson/control-room/commit/14c034b5866f7fcd998c016e3444af86bb6eadc8))
* **ui:** show frequency for the correct synchronous grid ([739f98b](https://github.com/mtandersson/control-room/commit/739f98bd0b9e1179d3b5674f174601ddf42729f2))

## [0.9.0](https://github.com/mtandersson/control-room/compare/v0.8.0...v0.9.0) (2027-01-01)


### New features

* **api:** answer every error with the same JSON object ([c79dc5a](https://github.com/mtandersson/control-room/commit/c79dc5a2bb1c778c6aa9400b19fdeb6d0ef373fa)), refs [#276](https://github.com/mtandersson/control-room/issues/276)
* **api:** provide bounded stored area price chart ([a35d07c](https://github.com/mtandersson/control-room/commit/a35d07c96232c3c3caf67fbec886836625f1df36))
* **api:** serve stored-only historical zone frames ([10ad721](https://github.com/mtandersson/control-room/commit/10ad721d9b273e38bae642fe01620c7b90b38765)), refs [#283](https://github.com/mtandersson/control-room/issues/283)
* **collector:** backfill retained European interval history ([7e37c75](https://github.com/mtandersson/control-room/commit/7e37c75a3cdb3fc8bdcc0e7a9d6fbce38e75ed41))
* **collector:** collect European power and consumption in background ([2a6f2ac](https://github.com/mtandersson/control-room/commit/2a6f2ac4607d4339201b3d63df05c223529a685b))
* **coverage:** audit stored data coverage by zone and source ([e477d37](https://github.com/mtandersson/control-room/commit/e477d379c826300a7ad89e2d6d0079e3f260fd20))
* extend physical flow backfill to 400 days ([d55f675](https://github.com/mtandersson/control-room/commit/d55f6757197d2514b237761f0bce0b4acbfdf911))
* **history:** collect synchronous-area frequency continuously ([d6cfb54](https://github.com/mtandersson/control-room/commit/d6cfb548db9b7e759f8980c7bdb4933da396018b))
* **history:** compare bidding zones over complete periods ([93cbcdf](https://github.com/mtandersson/control-room/commit/93cbcdf5a53cec14809b071ff7ce6eca361c476e)), refs [#310](https://github.com/mtandersson/control-room/issues/310)
* **history:** compare production with retained prior-year hours ([a62d3e9](https://github.com/mtandersson/control-room/commit/a62d3e9c64945b6b1689348dd54f2c858e4404db))
* **history:** repair evidenced gaps with bounded backfill ([8e5ee78](https://github.com/mtandersson/control-room/commit/8e5ee78989e45728c6172d75f700df7d97824eca))
* **history:** retain measured synchronous-area frequency ([f2439a6](https://github.com/mtandersson/control-room/commit/f2439a60a6e8c4fa5fb616ddf0498cac3df85902)), refs [#311](https://github.com/mtandersson/control-room/issues/311)
* **map:** compare connection power and observed peaks ([183d552](https://github.com/mtandersson/control-room/commit/183d552842b3ab2e7790d69025ff3411d56df062)), refs [#301](https://github.com/mtandersson/control-room/issues/301)
* **map:** compare flows with reported capacity or observed peaks ([88ce73a](https://github.com/mtandersson/control-room/commit/88ce73a9904203ba0df8b66584239e6a6ec1f3e6))
* **map:** extend stored history timeline to 90 days ([e10085f](https://github.com/mtandersson/control-room/commit/e10085fd33085c9ddfc5498d950d6b730f65725e)), refs [#309](https://github.com/mtandersson/control-room/issues/309)
* **production:** include nearby completed days in live and historical normals ([8afabd0](https://github.com/mtandersson/control-room/commit/8afabd0fd55d3576c6f23ac431e176f975f4f3e7))
* reuse sortable connection table in area view ([935c7bd](https://github.com/mtandersson/control-room/commit/935c7bdec729979495297568481213de51d54abf))
* sort Europe flow and transfer capacity columns ([c06b834](https://github.com/mtandersson/control-room/commit/c06b834c71e73c7a4889210c63e6c3480dffa57b))
* **store:** compile-check stable SQLite queries offline ([687c5f6](https://github.com/mtandersson/control-room/commit/687c5f62c4849a7ea45954d114dcde5f35e465b5))
* **ui:** add an accessible mobile views menu ([559b2e4](https://github.com/mtandersson/control-room/commit/559b2e4ba651203876475c3a29703b6f49234dac))
* **ui:** add history-first connection detail panel ([d38a135](https://github.com/mtandersson/control-room/commit/d38a135375feec851d291ff9e48f7cdb5fcb67f9))
* **ui:** diverge connection capacity bars about zero ([dc42a7c](https://github.com/mtandersson/control-room/commit/dc42a7c6ca43ca2a8b088cadf1a872f7c6337565))
* **ui:** navigate historical area readings through the price chart ([0a8be3f](https://github.com/mtandersson/control-room/commit/0a8be3f20b3a4425401c59912dc87347b0ca4b4d))
* **ui:** present aligned energy balance as an operator panel ([2c17ad3](https://github.com/mtandersson/control-room/commit/2c17ad36d48774197b546dfabf367e41bf24f50b))
* **ui:** show relative time while scrubbing map history ([f79a75c](https://github.com/mtandersson/control-room/commit/f79a75c000ec9784fa884099a43690e821a52950))
* **ui:** show stored historical energy details in zone drawer ([3d69e8f](https://github.com/mtandersson/control-room/commit/3d69e8f3020aff72dc82281c24218b90f73bfbcf))


### Bug fixes

* **api:** avoid scheduling flow reads for stored-only frames ([1a3f317](https://github.com/mtandersson/control-room/commit/1a3f3174edb011c0fa09d086aee6fd6fe93283f6))
* **api:** disclose British transmission-grid history scope ([b08074f](https://github.com/mtandersson/control-room/commit/b08074f15543387f480a688754ddd23d31e84880))
* **api:** update Utoipa 6 and regenerate equivalent contract ([a56750c](https://github.com/mtandersson/control-room/commit/a56750c3211b46a900e229904357d47c84b8e130))
* **api:** validate explorer time order before subtraction ([bd2d53f](https://github.com/mtandersson/control-room/commit/bd2d53f08eb8b2f7ce95e9b0c2216dfde6ed7e20))
* **coverage:** audit elapsed intervals and suspend live reads ([cc9d900](https://github.com/mtandersson/control-room/commit/cc9d900a091f5fa15d56171844fd2f7fe89933c4))
* **coverage:** authorize operator-derived coverage ([0e07771](https://github.com/mtandersson/control-room/commit/0e07771432b0a5cc328d45a64726f9175ac508af))
* **coverage:** include Nordic directional JAO observations ([146f595](https://github.com/mtandersson/control-room/commit/146f595c9a6f7dd2334bc1b89da82f0bf6443d04))
* **coverage:** require derivative grants and guard stopped readers ([4c0e122](https://github.com/mtandersson/control-room/commit/4c0e122b84c80921fea424bc2dea7e7f92c27c3b))
* **data:** preserve missing Grid delivery slots ([fddbc87](https://github.com/mtandersson/control-room/commit/fddbc879392d97f4664deab59064ce260bb25746)), refs [#313](https://github.com/mtandersson/control-room/issues/313)
* **explorer:** validate typed pagination keys before SQL reads ([09758d9](https://github.com/mtandersson/control-room/commit/09758d97842213ea82adc4285ed557ee519953bc))
* **history:** use stored backfills for historical production normals ([acb80ca](https://github.com/mtandersson/control-room/commit/acb80ca76f2b867db783a20ad3d51e68c50e6b94))
* **live:** bound each queued visit to one pass over its origins ([9f8bcae](https://github.com/mtandersson/control-room/commit/9f8bcae55884cedb0684d0fc1a362cf1387a32b7))
* **live:** catch up after the initial SSE subscription ([65c74cb](https://github.com/mtandersson/control-room/commit/65c74cbc9de0c447ac27e41d1ead51785abb129a)), refs [#308](https://github.com/mtandersson/control-room/issues/308)
* **live:** queue selected refreshes fairly and retry from completion ([e5249f0](https://github.com/mtandersson/control-room/commit/e5249f03bc363e84b7f86747413de7141968bd26))
* **live:** serve cached zone power before refreshing ([83e9490](https://github.com/mtandersson/control-room/commit/83e9490101fc2d3405b3d5a4a997a7785018f82e)), refs [#291](https://github.com/mtandersson/control-room/issues/291)
* **map:** compact the mobile timeline ([74906d3](https://github.com/mtandersson/control-room/commit/74906d37637c5837db07be779329bed84efccccd))
* **map:** keep mobile history and legend controls reachable ([0472a53](https://github.com/mtandersson/control-room/commit/0472a530629e80cbafe1a1e57682495e5e742da6))
* **map:** preserve zone drawer layout in history ([0daa636](https://github.com/mtandersson/control-room/commit/0daa636990904ce53ed85c8ebafec57e87135492))
* **map:** retain day-price chart while historical frames load ([137db21](https://github.com/mtandersson/control-room/commit/137db21aba90062f066b40f443cbdd1d6f1ca1a0))
* **store:** reject negative schema versions before migration ([990a83f](https://github.com/mtandersson/control-room/commit/990a83ff2977a2b8fe619d6daf3e885716a0ca6e))
* **theme:** expire manual choices after one hour ([e2bbd6e](https://github.com/mtandersson/control-room/commit/e2bbd6ef9201933ac076c1c310ba827964c64984))
* **ui:** attribute all contributing historical readings ([32209b9](https://github.com/mtandersson/control-room/commit/32209b952a103b2d9f207b1c6dca421f72aa12c6))
* **ui:** clarify exceptional reading quality in context ([ea99292](https://github.com/mtandersson/control-room/commit/ea9929210afe812d0a307e9107c265c5ee25eb2c))
* **ui:** group Swedish bidding zones in selectors ([847c783](https://github.com/mtandersson/control-room/commit/847c783030fe0e2479bf84973a1b10a44d2fcf64)), refs [#265](https://github.com/mtandersson/control-room/issues/265)
* **ui:** keep additional historical readings behind a disclosure ([cccf4b0](https://github.com/mtandersson/control-room/commit/cccf4b0d6fbbcbc29c632ab0c219c7e4ae501f5e))
* **ui:** keep area time navigation stored-only and exact ([d2a8b87](https://github.com/mtandersson/control-room/commit/d2a8b87cff38ab7b7c0ee0cf7110fbf833f3a669))
* **ui:** simplify energy balance MW precision ([7d14d67](https://github.com/mtandersson/control-room/commit/7d14d67c976c938b0ea5156037a885cdc4657809))

## [0.8.0](https://github.com/mtandersson/control-room/compare/v0.7.0...v0.8.0) (2026-12-31)


### New features

* **api:** derive OpenAPI contract and test real HTTP responses ([90522d3](https://github.com/mtandersson/control-room/commit/90522d3c3ba8260f5e79711e3a8e7f3ffc078d56))
* **explorer:** use typed data and basemap API operations ([aecbc0a](https://github.com/mtandersson/control-room/commit/aecbc0a08974d3919cbfd0671ff1836afd6813a7))
* **frontend:** generate typed API SDK and migrate dashboard reads ([4bff061](https://github.com/mtandersson/control-room/commit/4bff06125d6232a9f820dfa68de4e2c5206374ee))
* **live:** show history from the same sources as the zone panel ([0e89e27](https://github.com/mtandersson/control-room/commit/0e89e278a1465b998baa57183616e932b884a8cc)), refs [#252](https://github.com/mtandersson/control-room/issues/252)

## [0.7.0](https://github.com/mtandersson/control-room/compare/v0.6.0...v0.7.0) (2026-12-31)


### New features

* **api:** query stored intervals and coverage for the private data explorer ([80111aa](https://github.com/mtandersson/control-room/commit/80111aaf631d1c61b8e21bbd8495cf293c0b9beb))
* **dashboard:** compare stored series and inspect observations in the Data tab ([971d6d6](https://github.com/mtandersson/control-room/commit/971d6d68e26ac5807b45ba59551f9988c6afdd72))
* **live:** convert prices with the exchange rate of their own day ([1cfee9f](https://github.com/mtandersson/control-room/commit/1cfee9fa9c100ef374822cfc8353e7cc27265a63)), refs [#223](https://github.com/mtandersson/control-room/issues/223)
* **live:** fill in production and consumption that ENTSO-E lacks ([b298a0e](https://github.com/mtandersson/control-room/commit/b298a0ef09688ae705142dcc487d56b37eec780c)), refs [#230](https://github.com/mtandersson/control-room/issues/230) [#231](https://github.com/mtandersson/control-room/issues/231) [#233](https://github.com/mtandersson/control-room/issues/233)
* **live:** show German wind and solar without the operators that do not report ([9366134](https://github.com/mtandersson/control-room/commit/93661349f720d3fb20b41dce6efe536268b9fd84)), refs [#226](https://github.com/mtandersson/control-room/issues/226)
* **live:** show Iceland's day-ahead price, with history ([2d6b6b1](https://github.com/mtandersson/control-room/commit/2d6b6b15eb37f6297d8d37e838ee265ad0ca30bb)), refs [#224](https://github.com/mtandersson/control-room/issues/224)
* **live:** show new values as soon as the server has read them ([5c5ac1b](https://github.com/mtandersson/control-room/commit/5c5ac1bc61c98a850600a9c36e585cf2a4f71774)), refs [#245](https://github.com/mtandersson/control-room/issues/245)
* **map:** reveal flows and zone balances as the map zooms in ([ca2d23d](https://github.com/mtandersson/control-room/commit/ca2d23d574becaa9d1cdfdd07e0121bcb77cbe49))


### Bug fixes

* **live:** keep the latest day of zones that report the day after ([9ed8c0f](https://github.com/mtandersson/control-room/commit/9ed8c0ffe5ebd0706c30dca2e0d0d4d7408d6600)), refs [#232](https://github.com/mtandersson/control-room/issues/232)
* **live:** show consumption up to the last whole hour ([434ce6a](https://github.com/mtandersson/control-room/commit/434ce6a2c6076f6422b64b8333a7e3116168e291)), refs [#228](https://github.com/mtandersson/control-room/issues/228)
* **map:** keep zone labels on their place when zooming ([a6bcdef](https://github.com/mtandersson/control-room/commit/a6bcdef90ff7fcabf08564d0bde6b2aa01ec83d0)), refs [#241](https://github.com/mtandersson/control-room/issues/241)
* **map:** show no share of a capacity that only limits trade ([4c776f2](https://github.com/mtandersson/control-room/commit/4c776f2fe331b82503108ba8b584b39f12c44800)), refs [#242](https://github.com/mtandersson/control-room/issues/242)
* refine dashboard flow arrow coordinates ([2e868f0](https://github.com/mtandersson/control-room/commit/2e868f04cb28ad221ad0dbd09cb1f85137f340d3))

## [0.6.0](https://github.com/mtandersson/control-room/compare/v0.5.0...v0.6.0) (2026-12-31)


### ⚠ BREAKING CHANGES

* the server always reads its sources, and CONTROL_ROOM_ENABLE_PRIVATE_LIVE is no longer read. Listening on anything but loopback, as in a container, needs CONTROL_ROOM_PRIVATE_LIVE_ALLOW_REMOTE=1. CONTROL_ROOM_OFFLINE=1 starts the server without contacting any source. /api/v1/snapshot, /api/v1/series, /api/v1/sources and /api/v1/borders are gone.

### New features

* **live:** ask for new data when the server expects it ([132cc3c](https://github.com/mtandersson/control-room/commit/132cc3c9b922c0652213e25cd7cc770ce3604b7f))
* **live:** flag persistent daily zone balance gaps ([9a30969](https://github.com/mtandersson/control-room/commit/9a30969e1612fa7850957e20cd07e8e1de77e37d)), refs [#234](https://github.com/mtandersson/control-room/issues/234)
* **live:** let the map price colours use a fixed scale ([16ff1b5](https://github.com/mtandersson/control-room/commit/16ff1b582477b9952cd61695293b443a48a27cf3)), refs [#193](https://github.com/mtandersson/control-room/issues/193)
* **live:** make in and out clear headings with sums in the energy balance ([0bf82a5](https://github.com/mtandersson/control-room/commit/0bf82a566cba9196ae1791c8526db27a12b88f87)), refs [#219](https://github.com/mtandersson/control-room/issues/219)
* **live:** remember the visitor's choices between visits ([16ff1b5](https://github.com/mtandersson/control-room/commit/16ff1b582477b9952cd61695293b443a48a27cf3)), refs [#194](https://github.com/mtandersson/control-room/issues/194)
* **live:** show more on the map when zooming in ([73c9c32](https://github.com/mtandersson/control-room/commit/73c9c320a215e4584989a0e20ef85d094487f7dc)), refs [#215](https://github.com/mtandersson/control-room/issues/215)
* **live:** show the same value everywhere, from one collection for all of Europe ([2d68999](https://github.com/mtandersson/control-room/commit/2d689999bb59c849afe10670739dc6a9c704400f)), refs [#180](https://github.com/mtandersson/control-room/issues/180)
* **live:** show the theme button as a sun or a moon ([0d3acdc](https://github.com/mtandersson/control-room/commit/0d3acdcecd231f4dc1a76e799f4f01d79cb681b2)), refs [#186](https://github.com/mtandersson/control-room/issues/186)
* **live:** show what production is normal and what is not reported ([71483c6](https://github.com/mtandersson/control-room/commit/71483c69b5fc8c7453e53ec766d864d99e5792d5))
* remove the demo mode with invented data ([e64d186](https://github.com/mtandersson/control-room/commit/e64d1860c26a03e4ae711884684926899147eee9)), refs [#185](https://github.com/mtandersson/control-room/issues/185)
* show directional price spreads and hourly flow values ([#221](https://github.com/mtandersson/control-room/issues/221)) ([c783b1e](https://github.com/mtandersson/control-room/commit/c783b1ee331241cdb8c6d1f553238b9c1ccbf0a0))


### Bug fixes

* adjust cross-border flow arrows and set four zone positions ([217fb2a](https://github.com/mtandersson/control-room/commit/217fb2ae65c503d038396daf893438b97bf37cd2))
* **deps:** update dependency maplibre-gl to v6 ([f516eaf](https://github.com/mtandersson/control-room/commit/f516eaf514ba48ae09ce045680bbb3841675a8c4))
* **deps:** update rust crate reqwest to 0.13 ([d815c7e](https://github.com/mtandersson/control-room/commit/d815c7e96a271bfe4628b4dcefb5a99ea7425cde))
* **deps:** update rust crate sha2 to 0.11 ([301760b](https://github.com/mtandersson/control-room/commit/301760b64209720d674d3442332b317b52f015bd))
* **deps:** update rust crate sqlx to 0.9 ([b1fb50f](https://github.com/mtandersson/control-room/commit/b1fb50f697da3fe9debd05b0970510e05f8d20d1))

## [0.5.0](https://github.com/mtandersson/control-room/compare/v0.4.0...v0.5.0) (2026-12-30)


### New features

* **db:** list the schema versions that a database has had ([d9eab10](https://github.com/mtandersson/control-room/commit/d9eab10328cf51f3ba9c6c135a1c1ac20592f7cb)), refs [#179](https://github.com/mtandersson/control-room/issues/179)
* **live:** add a button to switch between light and dark ([78216d4](https://github.com/mtandersson/control-room/commit/78216d4dfbe53a24f749734c28c86bef11b18700)), refs [#164](https://github.com/mtandersson/control-room/issues/164)
* **live:** combine countries and bidding zones in the production mix ([bd1f091](https://github.com/mtandersson/control-room/commit/bd1f091c770eda1435141e3e22b73b0627bdba48)), refs [#168](https://github.com/mtandersson/control-room/issues/168)
* **live:** list whole countries in the production mix ([7447fdc](https://github.com/mtandersson/control-room/commit/7447fdc26cab5a80aeba41a4f7c4f390efeae3bc)), refs [#167](https://github.com/mtandersson/control-room/issues/167)
* **live:** move the map's arrows and zone names by dragging them ([ef4c9c6](https://github.com/mtandersson/control-room/commit/ef4c9c652bf4703c53125b2a60a48e20c46748cc)), refs [#170](https://github.com/mtandersson/control-room/issues/170)
* **live:** say in the log and health check when a source stops answering ([6469782](https://github.com/mtandersson/control-room/commit/64697828a55d815d0c5f9dfcd8beac82216a87d9))
* **map:** sharper coasts and shared borders between zones ([cb62384](https://github.com/mtandersson/control-room/commit/cb623849ada0ee750133c088406ffff30ba3ce21)), refs [#165](https://github.com/mtandersson/control-room/issues/165)


### Bug fixes

* **live:** keep all requests to the Grid API at one pace ([fcc1b7c](https://github.com/mtandersson/control-room/commit/fcc1b7c0b02764153877825ca35f4007272a55b0))
* **live:** keep southern Sweden visible on phones and fold long tables ([248ab5e](https://github.com/mtandersson/control-room/commit/248ab5ecf11ff6070f995e659908c92592d5b54f))
* **live:** keep the map steady while the time slider is dragged ([5d77884](https://github.com/mtandersson/control-room/commit/5d77884157cd7c7df7507b8d66d9816ccec0d40b)), refs [#166](https://github.com/mtandersson/control-room/issues/166)
* **live:** keep the market index price and the controls in view ([f8364a1](https://github.com/mtandersson/control-room/commit/f8364a17594d4ccdb7b5d42f62ce0a090b249b6f))
* **live:** keep the panel empty until an earlier hour is in ([b779276](https://github.com/mtandersson/control-room/commit/b779276fa4a6b6de7731dcefeca48b9ee0b80b9d))
* **live:** make an earlier time obvious and drop expired prices ([652461a](https://github.com/mtandersson/control-room/commit/652461a6468a3d218fdd7928c9c93838f27851a3)), refs [#175](https://github.com/mtandersson/control-room/issues/175)
* **live:** show the newest flow on Swedish borders ([69a4373](https://github.com/mtandersson/control-room/commit/69a437330be357744bbb55dc5311931034f843b1)), refs [#178](https://github.com/mtandersson/control-room/issues/178)
* **live:** use the common area names in the European connections ([a571edb](https://github.com/mtandersson/control-room/commit/a571edb66b6ec5da4d43c15c75a8c9b5d86a2bdd))
* **map:** make zone borders visible in dark mode ([3601be6](https://github.com/mtandersson/control-room/commit/3601be6f8d2d86f0d6c1bda9b3299011df0932c0)), refs [#163](https://github.com/mtandersson/control-room/issues/163)

## [0.4.0](https://github.com/mtandersson/control-room/compare/v0.3.0...v0.4.0) (2026-12-30)


### ⚠ BREAKING CHANGES

* **live:** CONTROL_ROOM_LIVE_CACHE is replaced by CONTROL_ROOM_DATABASE. data/private-live.sqlite is no longer read and can be deleted. The server does not start if it cannot open the database.
* import-flow, import-neso, scheduled-flow and collect are removed, and CONTROL_ROOM_ENABLE_PUBLIC_FLOWS, CONTROL_ROOM_ENABLE_NESO_NAMED_LINK_HISTORY and CONTROL_ROOM_PERSISTED_DB no longer have any effect. Existing history database files are not touched.

### refactor

* remove the public history mode ([76fc51b](https://github.com/mtandersson/control-room/commit/76fc51b72e601cf4c72e313480cb1338f850e7ee))


### New features

* **live:** add a wall screen view and scale the map on large windows ([79afb39](https://github.com/mtandersson/control-room/commit/79afb3988228adf614c67b85a5e762726f3fb777))
* **live:** browse back up to seven days on the map ([0313f09](https://github.com/mtandersson/control-room/commit/0313f099a4abc98a20d74282d501948d0e8811f5)), refs [#126](https://github.com/mtandersson/control-room/issues/126)
* **live:** collect in the background around the clock ([234dd4d](https://github.com/mtandersson/control-room/commit/234dd4d54564227fc7606548d58b636a7d98126d))
* **live:** keep everything that is read in one database ([de6e639](https://github.com/mtandersson/control-room/commit/de6e63946b2e50104181fd0be0f1755215737202))
* **live:** read production per type for every month ([bee1da9](https://github.com/mtandersson/control-room/commit/bee1da90c8969e38e0e5cc60d356d2a9f23d5249)), refs [#128](https://github.com/mtandersson/control-room/issues/128)
* **live:** show a zone's price and consumption per day and month ([9c1ea92](https://github.com/mtandersson/control-room/commit/9c1ea9238ef86a5f39e78ef572f51706f2d63add)), refs [#126](https://github.com/mtandersson/control-room/issues/126) [#9](https://github.com/mtandersson/control-room/issues/9)
* **live:** show net import and energy balance per zone ([5cbf414](https://github.com/mtandersson/control-room/commit/5cbf414250f9ce475807df3d757378bc1952e7de)), refs [#127](https://github.com/mtandersson/control-room/issues/127)
* **live:** show offered capacity where no NTC is published ([4e8319c](https://github.com/mtandersson/control-room/commit/4e8319cd5ad59f2655cf4fb45f79ee7f12c7a20b))
* **live:** show the production mix per year and month ([2806e90](https://github.com/mtandersson/control-room/commit/2806e90cb5c8305b008fe333facab05b0d44e8da)), refs [#128](https://github.com/mtandersson/control-room/issues/128)
* **live:** show tomorrow's prices and a price table ([1c23a40](https://github.com/mtandersson/control-room/commit/1c23a40f2e059444e578ab0b8e2857bd7c0fdfa4))
* **live:** show Türkiye's day-ahead price ([bb1cbce](https://github.com/mtandersson/control-room/commit/bb1cbce8763cf849a5f4b779816194db251b092d)), refs [#155](https://github.com/mtandersson/control-room/issues/155)
* **live:** show Ukraine's and Moldova's prices and fill border gaps ([e45b616](https://github.com/mtandersson/control-room/commit/e45b6165f0afed1e06a0b2431a79495d8251654e))


### Bug fixes

* **ci:** publish latest from successful main builds ([f1dad69](https://github.com/mtandersson/control-room/commit/f1dad69e9101774c1b592f817d19b06e6ed748b9))
* give up on a stalled request after a minute so the page asks again ([736ec87](https://github.com/mtandersson/control-room/commit/736ec87da32b4c751f0fb2afc2c2d01a78a1aceb))
* **live:** keep Türkiye's price before 14:00 Turkish time ([0771bfa](https://github.com/mtandersson/control-room/commit/0771bfa8d244ac7f6ef202b2cc332dfb3d28e7e9))
* **live:** move keyboard focus with the zone panel ([63e4130](https://github.com/mtandersson/control-room/commit/63e4130b070e79441ebb7233853e8a9fda9f66e7))
* **live:** never show one hour under another, and complete the history ([d74d713](https://github.com/mtandersson/control-room/commit/d74d713eff2a2c660b21256db13af62e20461521))
* **live:** take interval lengths from the points, not the series label ([6bdea22](https://github.com/mtandersson/control-room/commit/6bdea22175e0356b5adff45a1390ab6ff0a4f5a0))
* **map:** give the background map light colours in the light theme ([a068404](https://github.com/mtandersson/control-room/commit/a06840431748213412024833b209eb40cb9f8a2e))
* **map:** shorten and level the arrow between SE2 and NO3 ([0eccccc](https://github.com/mtandersson/control-room/commit/0eccccc39ee362153d62c8d2ca5affa53f9772ea))
* **rights:** keep sources available until 30 December 2027 ([4493a9a](https://github.com/mtandersson/control-room/commit/4493a9a4b1daa795524ca9741fd723b8a02a4b31)), refs [#130](https://github.com/mtandersson/control-room/issues/130)


### Performance

* **live:** stop slow sources from holding up the first map ([58d150e](https://github.com/mtandersson/control-room/commit/58d150e7e5210acabaec65966215884a011060e0)), refs [#125](https://github.com/mtandersson/control-room/issues/125)

## [0.3.0](https://github.com/mtandersson/control-room/compare/v0.2.0...v0.3.0) (2026-12-30)


### New features

* **live:** follow the system theme and open a zone panel from the map ([36d9eea](https://github.com/mtandersson/control-room/commit/36d9eeabd3e2182209f6163173d09568af733614))
* **live:** open on a full-window map with prices, flows and capacity use ([45764a1](https://github.com/mtandersson/control-room/commit/45764a18cf40745193571ddd744855dd4bcfc44b))
* **live:** read Europe's data from ENTSO-E with an ENTSOE token ([1d0eb19](https://github.com/mtandersson/control-room/commit/1d0eb193a3ce8aaebb5d2b55567a53828f6adfb0))
* **live:** read production per type and grid frequency ([0dd1e68](https://github.com/mtandersson/control-room/commit/0dd1e686587f8eba83becd31a7acd8ccc0220f0a))
* **live:** show Great Britain's price, flows and generation ([e3aa9bb](https://github.com/mtandersson/control-room/commit/e3aa9bb443c4d30af03454c6ac1a6c5dbe315f7b))
* **map:** add hand-placed flow arrow paths for every border ([81a4a21](https://github.com/mtandersson/control-room/commit/81a4a21a31c204c444d875bfe6b87398654c9e06))


### Performance

* **http:** compress and cache the embedded frontend ([32eabfd](https://github.com/mtandersson/control-room/commit/32eabfd7981fc664948506c3b79247266f6359aa))

## [0.2.0](https://github.com/mtandersson/control-room/compare/v0.1.0...v0.2.0) (2026-12-30)


### New features

* add bounded in-process ingestion scheduler ([5b6a895](https://github.com/mtandersson/control-room/commit/5b6a895895fe5f7a395d3872b5004c88955badc4))
* add disconnected ENTSO-E physical flow XML parser ([39fef66](https://github.com/mtandersson/control-room/commit/39fef669d42f42b2381aaf1bba2a7214b319573f))
* add disconnected OMIE day-ahead price parser ([042e7f2](https://github.com/mtandersson/control-room/commit/042e7f280d845baf5d63cfe515908bf48c0acb48))
* add explicit historical physical flow view ([fb52f79](https://github.com/mtandersson/control-room/commit/fb52f797aee8e9d3a78169cf622c3ebdaa9c8444))
* add interactive Nordic dashboard and European zone geometry ([0d21716](https://github.com/mtandersson/control-room/commit/0d217169783d13c9d083f1f815057aae88184fc9))
* add opt-in Nordic multi-pilot scheduler supervisor ([571e012](https://github.com/mtandersson/control-room/commit/571e0124e263614901fe805ff5a38e2d46e730c7))
* add optional local PMTiles map context ([8711f34](https://github.com/mtandersson/control-room/commit/8711f347657348c1fd1344694b2753865907d369))
* bootstrap single-process control room demo ([7144e3f](https://github.com/mtandersson/control-room/commit/7144e3f3eecfa11122ed9e77e96bbae6d8278d31))
* **config:** read settings from an untracked .env file ([c6ebca7](https://github.com/mtandersson/control-room/commit/c6ebca72bf8c07a37c21f7a85ede673b4453ec59))
* define reviewed permanent provider gap dispositions ([12af696](https://github.com/mtandersson/control-room/commit/12af696c26d511cfa70d56c59836fe7ed3d66e01))
* **demo:** expand synthetic dashboard data across Europe ([9fde512](https://github.com/mtandersson/control-room/commit/9fde51276e4731b233e58c1b1e3f07fefd958fb7))
* **demo:** present all European zones with decluttered geographic flows ([7f80b3e](https://github.com/mtandersson/control-room/commit/7f80b3e26f3495f72639a0ea2206b7925e0691a6))
* expose bounded rights-gated persisted snapshot and history ([d72c1b9](https://github.com/mtandersson/control-room/commit/d72c1b9cd215f8d205367aaab9538c2dd65c8e2c)), refs [#10](https://github.com/mtandersson/control-room/issues/10)
* **history:** add explicit named-link product read catalogs ([f96eb46](https://github.com/mtandersson/control-room/commit/f96eb4698f944c405bd5007d2f904231a6376cb3))
* **ingest:** add explicit bounded manual NESO import ([ffb94c0](https://github.com/mtandersson/control-room/commit/ffb94c00b83db27a56eaae154ea83466dcada2d9))
* **ingest:** derive bounded recent Nordic bootstrap and resume cursors ([1ebcffb](https://github.com/mtandersson/control-room/commit/1ebcffbac35752b872f54ec5b88db08246a8ee62))
* **ingest:** import bounded Nordic flows through reviewed rights gates ([89d1c2b](https://github.com/mtandersson/control-room/commit/89d1c2bb0f755917a58250ec0458323e28193ba7))
* **ingest:** schedule bounded NESO rolling named-link collection ([00ed6a8](https://github.com/mtandersson/control-room/commit/00ed6a8e2f066ef1ea5241749da487b5eb040ad5))
* **live:** add Energinet exchange and eSett settled consumption ([da5f5bd](https://github.com/mtandersson/control-room/commit/da5f5bd9e4c4f464f204712106d82fbf1e6a40a3))
* **live:** opt-in private view of real SE1–SE4 data ([8774b54](https://github.com/mtandersson/control-room/commit/8774b54fcabc0552d38b322373b1f8e82e08f3e7))
* **live:** read measured FI flows from Fingrid ([53fe62b](https://github.com/mtandersson/control-room/commit/53fe62b5d71dca60149f6e1b8545e419c25b88af)), refs [#105](https://github.com/mtandersson/control-room/issues/105)
* **live:** reuse private SQLite observations across restarts ([#118](https://github.com/mtandersson/control-room/issues/118)) ([7301fe5](https://github.com/mtandersson/control-room/commit/7301fe56e3bddae3764d32f4c23a3bded49af59f))
* **live:** show prices, flows and capacity across Europe ([1fe1ee2](https://github.com/mtandersson/control-room/commit/1fe1ee209c3ccb46bba91a1edd5a7869d6c3b6fc))
* **map:** give the overview more of the first screen ([#122](https://github.com/mtandersson/control-room/issues/122)) ([7de78d1](https://github.com/mtandersson/control-room/commit/7de78d1da76e2f8cbc37f97019fda1b335b95f21))
* **map:** offer explicit detailed geographic context ([d535b23](https://github.com/mtandersson/control-room/commit/d535b23d9cd8bf56a8fabe4188178bb449f5ff1a))
* **map:** open on Europe with multi-source zone details ([#120](https://github.com/mtandersson/control-room/issues/120)) ([e251f23](https://github.com/mtandersson/control-room/commit/e251f2350d297d2bffd62f450430a15b50d3a661))
* **map:** render compact schematic boundary flow indicators ([e610209](https://github.com/mtandersson/control-room/commit/e61020981ee201c6390562275141536d1d93813a))
* **map:** show restrained offline geographic place labels ([6f9f916](https://github.com/mtandersson/control-room/commit/6f9f91625502d6bd0b5d15a808811fe3619a2125))
* mount audited read-only flow history alongside optional basemap ([d46a222](https://github.com/mtandersson/control-room/commit/d46a222bd0d721455e4211eb66249e38b2bd955a)), refs [#10](https://github.com/mtandersson/control-room/issues/10)
* persist documented gap dispositions in scheduled transactions ([ffe034a](https://github.com/mtandersson/control-room/commit/ffe034a2ca642d8442f9401c864f4ddfa5f780af))
* persist typed electricity observations and revisions in SQLite ([7bac247](https://github.com/mtandersson/control-room/commit/7bac2477c8bbde6b996c3e18a2d0bfbe570b614d)), refs [#3](https://github.com/mtandersson/control-room/issues/3)
* preserve typed named-link flow identity and measurement end ([632bad6](https://github.com/mtandersson/control-room/commit/632bad68589c22b637cb69e3d1023e3255c823c7))
* prototype disabled bilateral ENTSO-E transport ([fdb75f7](https://github.com/mtandersson/control-room/commit/fdb75f766f832320ee9455623cb5607a5fccb2ed))
* release the code under the MIT licence ([b1f12df](https://github.com/mtandersson/control-room/commit/b1f12df9456992faf8ac10cd63292b5f8535c96f)), refs [#85](https://github.com/mtandersson/control-room/issues/85)
* **rights:** enforce provider policy at SQLite storage boundary ([4b0487d](https://github.com/mtandersson/control-room/commit/4b0487d7f500e2ef536af45fb0a597cc4b770494)), refs [#4](https://github.com/mtandersson/control-room/issues/4)
* **rights:** guard provider use with reviewed series permissions ([70738b7](https://github.com/mtandersson/control-room/commit/70738b7c3fff80a4da7a774c7ea736e59f127435)), refs [#4](https://github.com/mtandersson/control-room/issues/4)
* **rights:** provide explicit reviewed flow ingestion opt-in ([9549482](https://github.com/mtandersson/control-room/commit/95494820df0098e5e5f6de4f87d085297b1b7658)), refs [#4](https://github.com/mtandersson/control-room/issues/4)
* **sources:** add disconnected Elexon named-link parser ([a10ed4e](https://github.com/mtandersson/control-room/commit/a10ed4eef9374c145b7ac8ed673d89eb86378c89))
* **sources:** add disconnected Elia border-flow adapter ([5b7402d](https://github.com/mtandersson/control-room/commit/5b7402d2d263ad286f516d6d63e1186d0cca0939))
* **sources:** add disconnected NESO named-link outturn adapter ([5674898](https://github.com/mtandersson/control-room/commit/567489868ebb7bbbd2bcdcaa2066d3b4c49b10b2))
* **sources:** add disconnected Rebase physical-flow candidate ([04b8860](https://github.com/mtandersson/control-room/commit/04b88609ed0f4d94325159d8221b2a43e255a8ee))
* **sources:** normalize Energinet DK2 exchange without double counting ([71b8472](https://github.com/mtandersson/control-room/commit/71b847200ccd457b6e0173c21b38eec09d369394))
* **sources:** normalize historical Svk physical-flow pages ([2d61155](https://github.com/mtandersson/control-room/commit/2d6115592323e30a1b2b776501f0e5b24026aa1b))
* **sources:** stage typed opt-in NESO named-link imports ([a94586a](https://github.com/mtandersson/control-room/commit/a94586ac5e81beb6ac9f952498c538fa0cde32e5))
* **ui:** inspect exact physical flow paths and series ([b80ee3a](https://github.com/mtandersson/control-room/commit/b80ee3ad3f5327451e1c980286982fdf136f9124))
* **ui:** refresh retained observations during collection ([a4e3d3e](https://github.com/mtandersson/control-room/commit/a4e3d3e5d28e2bd0a9b927419ed399a6b2b9e51d))
* **ui:** render individually measured named-link history by product ([df5eadb](https://github.com/mtandersson/control-room/commit/df5eadbb1bb3972c74f7a18484a81b203cdfad33))
* unify opt-in no-key collectors and shared retained history ([c04841d](https://github.com/mtandersson/control-room/commit/c04841ddd23630469e5bda3e1f44298799ead5ac))


### Bug fixes

* **config:** read the Rebase Grid API key from REBASE_GRID ([a40da1b](https://github.com/mtandersson/control-room/commit/a40da1bf65fae75e99c4cba50d692be5e4ee1579))
* constrain Docker build context and exclude local secrets ([1e2fc7c](https://github.com/mtandersson/control-room/commit/1e2fc7cc9e93fa137b4166e80578043fc8dae62a))
* **demo:** include North Sea and Viking area links ([e03d24e](https://github.com/mtandersson/control-room/commit/e03d24ee466e7138f06c384f05341dbf5130b73b))
* enforce contiguous native windows, persisted identities and safe SQLite opening ([5867e11](https://github.com/mtandersson/control-room/commit/5867e1168a26cf6311777e49728d461b875aa0f2))
* **ingest:** respect NESO stated UTC publication schedule ([3f54a64](https://github.com/mtandersson/control-room/commit/3f54a6462db1b678e295e79cc014c18bd97fefba)), refs [#101](https://github.com/mtandersson/control-room/issues/101)
* keep tagged replays idempotent across policy and adapter versions ([2eabe9d](https://github.com/mtandersson/control-room/commit/2eabe9d13aa6298c5ed59c8b7faf6c9ea551fb47)), refs [#3](https://github.com/mtandersson/control-room/issues/3)
* **map:** distinguish price zones from neutral OSM context ([6e1a194](https://github.com/mtandersson/control-room/commit/6e1a1948cfc84a677b98f6e801e286b09cd018c2))
* **map:** follow Protomaps water and place schemas ([035fc77](https://github.com/mtandersson/control-room/commit/035fc770881da84fbe768ea1bc0ee9845e7a098d))
* **map:** honor cross-tab consent revocation and document operator reload ([ea9e144](https://github.com/mtandersson/control-room/commit/ea9e144a4e1b9e0afd90957e5b0759a9d4abff73))
* **map:** reserve actual map controls and flow arrow margins ([71739c5](https://github.com/mtandersson/control-room/commit/71739c5b0e016625cbe18bd98d0bd9b16f1de29f))
* preserve audited read-only access across schema versions ([d488e08](https://github.com/mtandersson/control-room/commit/d488e0819333752266889c4bbbd246ab4df0f9c0))
* preserve audited startup validation and gap-aware shared runtime ([1b838c4](https://github.com/mtandersson/control-room/commit/1b838c4a76f11235c56884f3d525228021b5f2be))
* preserve catch-up capacity after overlapping Svk windows ([5b77447](https://github.com/mtandersson/control-room/commit/5b77447e025dec39558f971af3d91e9e07cfea83))
* preserve earliest tagged receipt and redact observation diagnostics ([6e32ddd](https://github.com/mtandersson/control-room/commit/6e32ddd0da6ebe7309e682975cc36497c2a28081))
* preserve map arrow bearings under keyboard input ([68c3045](https://github.com/mtandersson/control-room/commit/68c30455df02b1e2fe39935e8e979c4961fc0671))
* redact configured persistence path from runtime diagnostics ([31a961c](https://github.com/mtandersson/control-room/commit/31a961cd9a61ad1d9e88c7e6abef3f1570d5876f))
* redact malformed history requests and disable response caching ([da1f316](https://github.com/mtandersson/control-room/commit/da1f3163a34b0fd6e2b0c44a45c064420314b113)), refs [#10](https://github.com/mtandersson/control-room/issues/10)
* require writable store before provider transport ([de20543](https://github.com/mtandersson/control-room/commit/de2054319c467bd11fce3f48a2ed8a224f28a52f))
* **rights:** bind cursor scopes and isolate synthetic data ([2e96c01](https://github.com/mtandersson/control-room/commit/2e96c01e9cfcd0723805b21ca00e29fb84ae34ec))
* **test:** bound and diagnose Chromium startup readiness ([ae7d614](https://github.com/mtandersson/control-room/commit/ae7d614981c011261f4025c9855257e3640a050a))
* **test:** close browser process group before profile cleanup ([f8d467e](https://github.com/mtandersson/control-room/commit/f8d467ee29e867ca6e4c85d0676e2944cda2d4ce))
* **ui:** bound historical chart and navigation at the epoch ([d473ca2](https://github.com/mtandersson/control-room/commit/d473ca2dc4ca6ccf1fe43c6be68423bbd2195191))
* **ui:** clarify local delivery timestamps and chart labels ([8280d29](https://github.com/mtandersson/control-room/commit/8280d295e201c496f672c53cd9c938d77b5e2c43))
* **ui:** preserve native thousandth-MW values in map labels ([c36d35a](https://github.com/mtandersson/control-room/commit/c36d35afd64bcada8ea92c5d1ea1159fdc511711))
* validate actual pooled connections and reject orphaned scheduled cursors ([65229a1](https://github.com/mtandersson/control-room/commit/65229a1ca1c111861dfd0433adf0d0ed1751434f))


### Performance

* avoid redundant dashboard requests during replay ([0dc70fb](https://github.com/mtandersson/control-room/commit/0dc70fb8b3ba7e17719969d85c1427a39b8aab33))
