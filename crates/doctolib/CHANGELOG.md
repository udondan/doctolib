# Changelog

## [1.0.0](https://github.com/udondan/doctolib/compare/doctolib-v0.1.1...doctolib-v1.0.0) (2026-12-31)


### ⚠ BREAKING CHANGES

* use clearer names for commands, options, settings and JSON fields

### Features

* add a download with the sign-in window for Linux desktops ([#79](https://github.com/udondan/doctolib/issues/79)) ([e8c6340](https://github.com/udondan/doctolib/commit/e8c63405f02be673e40192a9b4c826913f88ce2a))
* add settings such as country, insurance and location ([#24](https://github.com/udondan/doctolib/issues/24)) ([07a8668](https://github.com/udondan/doctolib/commit/07a8668040bb783e22b6420865e30230c6906b87))
* book and cancel appointments ([#25](https://github.com/udondan/doctolib/issues/25)) ([34890a8](https://github.com/udondan/doctolib/commit/34890a87e67aad877eb7ad0b7853c5f70292cc4d))
* book in France and Italy and request appointments ([#83](https://github.com/udondan/doctolib/issues/83)) ([4c0c74d](https://github.com/udondan/doctolib/commit/4c0c74da05bbd8f4c9f782fa6fb657ca91ca1c47))
* cache profiles for a day ([#71](https://github.com/udondan/doctolib/issues/71)) ([29f1f27](https://github.com/udondan/doctolib/commit/29f1f277ed231562d7c6e761342709fcf44f8190))
* choose appointment types for `earliest` with `--type` ([#29](https://github.com/udondan/doctolib/issues/29)) ([6224984](https://github.com/udondan/doctolib/commit/62249847fde2c5dcbfd946492e5a43216dcb2775))
* export appointments to your calendar with `-o ics` ([#61](https://github.com/udondan/doctolib/issues/61)) ([e1bf2d4](https://github.com/udondan/doctolib/commit/e1bf2d434b53a7ade9d1a8916f63f5fc8c74feea))
* fill in your credentials and sign in again automatically on macOS ([#32](https://github.com/udondan/doctolib/issues/32)) ([8ca3ea2](https://github.com/udondan/doctolib/commit/8ca3ea268621be7aa0d592bff69e58b8969fc876))
* filter appointments by time and weekday ([#55](https://github.com/udondan/doctolib/issues/55)) ([517ed5d](https://github.com/udondan/doctolib/commit/517ed5d49e40a88ac3f542308d53fab90605232e))
* filter by appointments open to new patients with `--new-patient` ([#27](https://github.com/udondan/doctolib/issues/27)) ([4bb6efd](https://github.com/udondan/doctolib/commit/4bb6efdfc03a868f7c44496ac99f40ae4737cf53))
* filter by gender with `--gender` ([#26](https://github.com/udondan/doctolib/issues/26)) ([b4da0e1](https://github.com/udondan/doctolib/commit/b4da0e1f1ee716c7089ca4097c9c6b51f6a18db8))
* find appointments within a number of days with `--within` ([#23](https://github.com/udondan/doctolib/issues/23)) ([84f6d19](https://github.com/udondan/doctolib/commit/84f6d19582a0ef5caf7790bd035c39d93ae5d923))
* hide practitioners and practices with a blocklist ([#36](https://github.com/udondan/doctolib/issues/36)) ([2780351](https://github.com/udondan/doctolib/commit/2780351e5dbf7a1e93c0cbe54ec10cb55e483304))
* let agents book and cancel appointments ([#35](https://github.com/udondan/doctolib/issues/35)) ([3f1e428](https://github.com/udondan/doctolib/commit/3f1e428c0fa94f0ff27c1291e513b8ecbe85a210))
* let agents sign in ([#34](https://github.com/udondan/doctolib/issues/34)) ([0484450](https://github.com/udondan/doctolib/commit/0484450176a0fc616a38b1cbf44d0b6cce578c98))
* list and download account documents ([#66](https://github.com/udondan/doctolib/issues/66)) ([5b9cbd2](https://github.com/udondan/doctolib/commit/5b9cbd2e9c2abdf8aeaeec511c0eb3b1ac9715df))
* list available appointments up to 180 days ahead ([#53](https://github.com/udondan/doctolib/issues/53)) ([2912e57](https://github.com/udondan/doctolib/commit/2912e57a0b60e8d9002732309cb39d19f7bec465))
* list the people in your account with `people` ([#61](https://github.com/udondan/doctolib/issues/61)) ([e1bf2d4](https://github.com/udondan/doctolib/commit/e1bf2d434b53a7ade9d1a8916f63f5fc8c74feea))
* open the sign-in window on Windows ([#78](https://github.com/udondan/doctolib/issues/78)) ([133c28e](https://github.com/udondan/doctolib/commit/133c28e8f64e91c70b5a761046cf59cc67627623))
* save searches and report new appointments ([#56](https://github.com/udondan/doctolib/issues/56)) ([410187b](https://github.com/udondan/doctolib/commit/410187b0a12a8541d249091f647a2d561e300214))
* show age limits and filter by age with `--age` ([#59](https://github.com/udondan/doctolib/issues/59)) ([4396ac7](https://github.com/udondan/doctolib/commit/4396ac73829ffdf347a157c3d02d40ce83c7ecd4))
* show distances and filter by radius with `--radius` ([#52](https://github.com/udondan/doctolib/issues/52)) ([2242f75](https://github.com/udondan/doctolib/commit/2242f7569ef126a92dec02357fb1d9b07874cc7c))
* show opening hours and other practice details ([#65](https://github.com/udondan/doctolib/issues/65)) ([43f775b](https://github.com/udondan/doctolib/commit/43f775b24e7b6c22c665a9426513addcdc23ac99))
* show past appointments with `--past`, and filter by person with `--for` ([#33](https://github.com/udondan/doctolib/issues/33)) ([aa86593](https://github.com/udondan/doctolib/commit/aa86593ae9208e67ddea129dba89c922e5b3f56a))
* show substitutes and appointments that are only available on request ([#57](https://github.com/udondan/doctolib/issues/57)) ([7abf9ce](https://github.com/udondan/doctolib/commit/7abf9ce24c5dd8fc85167068d90eb0e95a596d2a))
* sign in on Linux servers and in Docker ([#77](https://github.com/udondan/doctolib/issues/77)) ([88980bb](https://github.com/udondan/doctolib/commit/88980bb23804420bde92f72be810229e1ab8cf93))
* support accounts on doctolib.fr and doctolib.it ([#82](https://github.com/udondan/doctolib/issues/82)) ([2ecc534](https://github.com/udondan/doctolib/commit/2ecc5343dd208365a7384e2433a52f23e94c6efd))
* support France and Italy ([#21](https://github.com/udondan/doctolib/issues/21)) ([ab20b86](https://github.com/udondan/doctolib/commit/ab20b86e6872c16f41d6a72c22a03b38a16d5ec6))
* translate doctolib into German, French and Italian ([#75](https://github.com/udondan/doctolib/issues/75)) ([ebac627](https://github.com/udondan/doctolib/commit/ebac627506655a7e89408b42f5afb2942c8aee36))
* use clearer names for commands, options, settings and JSON fields ([eb83c4c](https://github.com/udondan/doctolib/commit/eb83c4c2c23d1de133e5a534afb70564bc7627e3))
* use the session for all queries when signed in ([#74](https://github.com/udondan/doctolib/issues/74)) ([c6dc7eb](https://github.com/udondan/doctolib/commit/c6dc7eb079bb5049405b598f18a29f6aa0cbd8f3))


### Bug Fixes

* keep agents from waiting for the sign-in window on Windows ([#85](https://github.com/udondan/doctolib/issues/85)) ([2f8a351](https://github.com/udondan/doctolib/commit/2f8a351e501054e168765ce7bde832ad7b5a9676))
* list past appointments ([#30](https://github.com/udondan/doctolib/issues/30)) ([eb525eb](https://github.com/udondan/doctolib/commit/eb525eb18fc82d1633cb96fe53dc3315aa7e5c6b))
* respect calendars that are closed to new patients with any insurance ([#59](https://github.com/udondan/doctolib/issues/59)) ([4396ac7](https://github.com/udondan/doctolib/commit/4396ac73829ffdf347a157c3d02d40ce83c7ecd4))
* respect which insurance each calendar accepts ([#29](https://github.com/udondan/doctolib/issues/29)) ([6224984](https://github.com/udondan/doctolib/commit/62249847fde2c5dcbfd946492e5a43216dcb2775))

## [0.1.1](https://github.com/udondan/doctolib/compare/doctolib-v0.1.0...doctolib-v0.1.1) (2026-12-30)


### Features

* list your own appointments ([#15](https://github.com/udondan/doctolib/issues/15)) ([15c4d93](https://github.com/udondan/doctolib/commit/15c4d93e866ee05c6f498b7a41ed89972f3fd355))
* sign in through a window on macOS ([#18](https://github.com/udondan/doctolib/issues/18)) ([db9b45a](https://github.com/udondan/doctolib/commit/db9b45a624e7bfcf8a8a6021dceb5c87f839b734))
* sign in with your Firefox session ([#19](https://github.com/udondan/doctolib/issues/19)) ([1653298](https://github.com/udondan/doctolib/commit/165329806b40db6c12663b03b355c7e294e36dee))

## 0.1.0 (2026-12-29)


### Features

* add shell completion ([#10](https://github.com/udondan/doctolib/issues/10)) ([21c2046](https://github.com/udondan/doctolib/commit/21c204676aefe2a33bfc2b4af03d08e8a2269dbb))
* look up specialties, practitioners and practices by name ([#6](https://github.com/udondan/doctolib/issues/6)) ([c67d5e0](https://github.com/udondan/doctolib/commit/c67d5e095604416e03e2bf551e56ae2375e9a41d))
* list available appointments and find the earliest ones ([#8](https://github.com/udondan/doctolib/issues/8)) ([ddd5185](https://github.com/udondan/doctolib/commit/ddd5185800f3e46f87148d6244f5bcc38b7c82f1))
* search for practitioners and view profiles ([#7](https://github.com/udondan/doctolib/issues/7)) ([d8cad60](https://github.com/udondan/doctolib/commit/d8cad6017196107f75ebaaacc85d5619c0a3bd89))
* add an MCP server ([#9](https://github.com/udondan/doctolib/issues/9)) ([6793edf](https://github.com/udondan/doctolib/commit/6793edf21b9ce243b71226413e4be52d05eea5e8))


### Bug Fixes

* complete the next word in Windows PowerShell ([#12](https://github.com/udondan/doctolib/issues/12)) ([98e8c1c](https://github.com/udondan/doctolib/commit/98e8c1c7960ea113ee170e384683d3e2f3a326ba))
