# Provider data rights

Every real value passes a register of reviewed grants, `src/rights/private_live.rs`,
before it is fetched, stored or served.

- A grant names the exact source, series and scope, who may see it, the
  attribution and terms, and the date the review expires. There are no wildcards;
  what is not listed is denied, and so is an ambiguous entry.
- All grants are restricted to the local owner. Nobody else can be granted access
  through a request, and there is no application login. The [owner-only network
  boundary](private-access.md) must prevent any other requester from reaching
  private handlers.
- After the review date the values are no longer read or shown, including stored
  ones, until the terms have been read again and the date is moved.

The dashboard's Sources view is a static catalogue of the reviewed source
names, series, scopes, attribution and terms, generated from the registry.
It contains no account configuration, observations or active-reader state.
After editing the grants, run `just sources` (with the frontend already built)
and commit the generated catalogue; the Rust tests verify it matches exactly.
Compact contextual credits retain required visible attribution and full terms;
the catalogue is not a new rights decision.

What the sources would allow in public is in the
[public release review](public-release-review.md), and the research behind it in
[data sources](data-sources.md) and [price sources](price-source-decision.md).
That a source answers without a key, or accepts one, says nothing about the right
to publish.

## Keys

`Confidential` holds a key and prints as `[REDACTED]`. Transport errors are
dropped rather than logged, because they can contain the address with its query.
Keep keys in the environment or in `.env`, which git and the container build
ignore, and never in source, tests or web assets.
