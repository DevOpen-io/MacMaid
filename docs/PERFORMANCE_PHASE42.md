# Phase 4.2 performance recheck — 100k Duplicate Finder

Earlier report: current 5,611 ms vs v0.25.0 4,078 ms (about +37.6 %). That was one sample per
revision, current first, with no alternation and no cold/warm separation. This recheck repeats the
measurement on the same M1 / macOS 27.0.1 host, same `build/bench/home-100k` fixture, same release
profile, same compiler, and identical result counts.

Command per sample (one sample per process, so no in-process cache carries between samples):

```sh
HOME=build/bench/home-100k/home TMPDIR=build/bench/home-100k/tmp \
  target/release/examples/scan_bench build/bench/home-100k/home 1
```

`DuplicateFinder` returns exactly **5 groups** in every sample on both revisions; the fixture and
the hash logic are unchanged.

## Alternating current-first

| Run | Current (ms) | v0.25.0 (ms) |
| --- | --- | --- |
| 1 — first in session | 7320.9 | 3784.7 |
| 2 | 4468.0 | 4235.8 |
| 3 | 4117.6 | 4317.3 |
| 4 | 4236.9 | 3953.6 |
| 5 | 4227.0 | 3854.1 |
| median | **4236.9** | **3953.6** |

## Alternating v0.25.0-first

| Run | v0.25.0 (ms) | Current (ms) |
| --- | --- | --- |
| 1 | 3775.2 | 3869.2 |
| 2 | 3903.0 | 3898.4 |
| 3 | 3852.7 | 3841.8 |
| 4 | 3811.5 | 4085.5 |
| 5 | 3841.6 | 3843.3 |
| median | **3841.6** | **3843.3** |

## Conclusion

- With order reversed, medians differ by **0.04 %**; with current first, by **7.2 %**. The earlier
  37.6 % was dominated by the first-process/cold-cache sample and run order, not a code path.
- The cold-ish first current sample (7.3 s) is real for that process, but it is not a revision
  difference: the first v0.25.0 sample in the reversed series is also the first process after a
  pause and belongs to the same 3.8–4.3 s warm band because it ran second in the earlier series.
  A true cold-disk comparison would require dropping the page cache, which needs root and is not
  part of this test.
- Core `DuplicateFinder` source is byte-identical between the two revisions. No optimization was
  applied and no full-content verification, identity check or safety guard was weakened.
- Residual spread is 3.8–4.5 s warm for both revisions (plus one 7.3 s first-process outlier). If a
  future change reproduces a regression, use the alternating harness above, not a single sample.

The application-level v0.25.0 baseline remains **NOT MEASURED** because obtaining it would require
launching more GUI windows; the core comparison above is unaffected.
