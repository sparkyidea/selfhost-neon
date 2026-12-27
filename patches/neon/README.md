# Neon patches

Patches applied on top of the `neon` submodule before it is built
(`Dockerfile` neon stage, `make neon-patch`). The submodule is
[Peat](https://github.com/Zabaca/peat), a fork of Neon; it keeps the `neon/`
path. Patches are applied in file name order by
`patches/apply-neon-patches.sh`, which skips a stack that is already
applied (recorded in `neon/.neond-patches-applied`) and fails the build if a
patch no longer applies, e.g. after bumping the submodule. Later patches may
build on earlier ones touching the same file.

Patches 0001 (retry preempted gc-compaction sub-jobs) and 0003 (drop key
history below the base image) are gone because Peat includes both, credited to
neond in its `NOTICE`. The numbers are not reused.

## Moving an existing checkout to Peat

The submodule URL changed and the old working tree has patches applied. This
discards any other local change in `neon/`:

```bash
git submodule sync neon
git -C neon reset --hard
rm -f neon/.neond-patches-applied
git submodule update --init --recursive neon
```

## 0002-safekeeper-remove-wal-without-wal-backup.patch

`safekeeper/src/remove_wal.rs` (`calc_horizon_lsn`),
`safekeeper/src/timeline_manager.rs` (`Manager::update_wal_removal`),
`safekeeper/src/pull_timeline.rs` (`start_snapshot`).

The safekeeper removes WAL segments below
`min(remote_consistent_lsn, backup_lsn, commit_lsn, flush_lsn)`. `backup_lsn` only
advances when the WAL backup task uploads segments to remote storage, and that
task only runs when the safekeeper is started with `--remote-storage`. neond
never gives the safekeeper remote storage (only the pageserver uploads to S3), so
`backup_lsn` stays at the timeline start and WAL is never removed, in both local
and S3 mode. Upstream documents `--disable-wal-backup` as "removes WAL ignoring
WAL backup horizon", but does not implement it. On a production install this
kept every WAL segment since the timeline was created (~142 GB for one busy
timeline, growing ~1.5 GB a day).

The patch:

- ignores `backup_lsn` in `calc_horizon_lsn` when WAL backup has no remote
  storage (no `--remote-storage`, or `--disable-wal-backup`), so WAL is removed
  once the pageserver has made it durable (`remote_consistent_lsn`). With remote
  storage configured the horizon is unchanged;
- makes `start_snapshot` (pull_timeline) stream WAL from `remote_consistent_lsn`
  in the same case, so a snapshot never asks for segments that were removed;
- adds unit tests for `calc_horizon_lsn`.

Consequence: without WAL backup there is no remote copy to fall back to, so a
reader that needs WAL older than `remote_consistent_lsn` (e.g. a logical
replication subscriber that has fallen that far behind) can no longer get it.
Pageserver ingest, branching, reset and point-in-time restore do not read
safekeeper WAL below that LSN.

Giving the safekeeper `--remote-storage` instead would only move the growth to
the bucket: the safekeeper never deletes offloaded WAL, and neond has no
recovery path that reads it.

Refreshing after a submodule bump: apply the patch in `neon/` (resolve
conflicts), then regenerate it with
`git -C neon diff -- safekeeper/ > patches/neon/0002-safekeeper-remove-wal-without-wal-backup.patch`
and check that `./patches/apply-neon-patches.sh neon` reports it as applied.

## 0004-walproposer-free-libpq-results.patch

`pgxn/neon/walproposer_pg.c` (`libpqwp_get_query_result`, `libpqwp_async_read`).

The WAL proposer reads the response to `START_WAL_PUSH` and the error that ends
a copy stream with `PQgetResult`, and never calls `PQclear`. Every connection
that the safekeeper rejects leaks two `PGresult` objects. Reconnects happen every
second, so a compute whose timeline was deleted on the safekeeper grows by about
8.6 MB an hour. On a production install one such process reached 2.1 GB in
10 days.

The patch:

- frees the result in `libpqwp_get_query_result` once its status is known;
- frees the result in `libpqwp_async_read` after the status check. The error text
  is read with `PQerrorMessage` from the connection, so it stays available.

`neon_walreader.c` uses the same two functions and is covered as well.

Refreshing after a submodule bump: apply the patch in `neon/` (resolve
conflicts), then regenerate it with
`git -C neon diff -- pgxn/neon/ > patches/neon/0004-walproposer-free-libpq-results.patch`
and check that `./patches/apply-neon-patches.sh neon` reports it as applied.

## 0005-neon-test-utils-include-varatt-only-on-pg16.patch

`pgxn/neon_test_utils/neontest.c`.

Peat includes `varatt.h`, which exists since PostgreSQL 16, without a version
check. Peat builds computes for 18 and 19 only, so it does not notice that the
extension no longer compiles on 14 and 15, which neond supports. The patch
includes the header on 16 and newer only; older versions get the same macros
from `postgres.h`.

Refreshing after a submodule bump: drop the patch if Peat has fixed the
include. Otherwise apply it in `neon/` and regenerate it with
`git -C neon diff -- pgxn/neon_test_utils/ > patches/neon/0005-neon-test-utils-include-varatt-only-on-pg16.patch`.
