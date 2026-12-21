# Speedometer 3.1: 0.2.78 against 0.2.77 on macOS, Linux and Windows

Measured from 20 to 21 December 2026, Europe/Madrid. Each platform ran 20
alternating pairs of the two releases on one machine: 0.2.78 first in odd
pairs, 0.2.77 first in even pairs. The ratio of a pair is the 0.2.77
geometric mean divided by the 0.2.78 geometric mean, which equals the 0.2.78
score over the 0.2.77 score: above 1 means 0.2.78 was faster. The table
reports the median of the 20 ratios. Score is 1000 divided by the geometric
mean in milliseconds.

| Platform | Machine | Median ratio | Range | 0.2.78 faster | Median score 0.2.77 / 0.2.78 |
| --- | --- | ---: | ---: | ---: | ---: |
| macOS | MacBook Air M5, macOS 27.2.1 | 0.97901 | 0.94971–1.00888 | 2 of 20 | 10.197 / 9.938 |
| Linux | Dell i7-12700H, WSL2 Ubuntu 24.04.5 | 1.01296 | 0.99903–1.02792 | 19 of 20 | 4.479 / 4.529 |
| Windows | Dell i7-12700H, Windows 11 (build 26200) | 0.99955 | 0.98172–1.01600 | 10 of 20 | 0.966 / 0.965 |

On this corpus 0.2.78 was 1.3 % faster on Linux, unchanged on Windows and
2.1 % slower on macOS. The macOS difference repeated in a separate check of
six more pairs (median 0.97864, 0.2.78 slower in all six); its cause is open
for 0.2.79. Scores are not comparable between platforms or with other
browsers.

## Builds

0.2.77 is the published release (`fcec778e`), from the official assets,
checked against their SHA-256 sums. The 0.2.78 builds come from the CI run
of `123783b42` (GitHub Actions run 50658092431): the published 0.2.78
(`ec87d5077`) adds only documentation to that revision, so the engine
code is the same. Each run checked `--version`.

| Platform | 0.2.77 SHA-256 | 0.2.78 SHA-256 |
| --- | --- | --- |
| macOS arm64 | `567e4b32725d5a04481e66a9a93aebe2ee544d5cab117b3f1211366d3af03622` | `6c362959ac50e634851eb3fd83ff2f6291dbcbefbf2c6b5ca22692da172a9f49` |
| Linux x64 | `78185f98ac62a183455fd241e2537cd742a57f6c2a1a83e6db1a6115650fb20c` | `ff41fb338c2653b60aa41274e19209527479640c5e213e21431100b1280d8b81` |
| Windows x64 | `5b248ef50f92426aa03e7e545e2c8ebc4ffcc4c496b2b104c6893843c7244dcb` | `9d25960e67f9e13421f2002e89df44ec8bac76c157774c948f49b5b0e3a94418` |

## Method

The [suite](https://github.com/WebKit/Speedometer/tree/1386415be8fef2f6b6bbdbe1828872471c5d802a)
(content digest `3ef56fd05b6de1c7dd520e0fa2e6ca08540a21e8fd872f369fb415c58eb8be3e`)
was served over loopback. Each run used a fresh profile and default settings
(JIT on, default process model, no debug environment):

```sh
rabbithole ui-bench "http://127.0.0.1:PORT/?iterationCount=3&startAutomatically" \
  --size 1280x900 --seconds 180 \
  --until "document.documentElement.dataset.visibleSection === 'summary'" \
  --eval "JSON.stringify([benchmarkClient.metrics.Geomean.mean,Object.values(benchmarkClient.metrics).map(m=>[m.name,m.values])])"
```

All 120 runs reached the summary and exported 199 metrics (20 workloads,
three iterations). `ui-bench` drives the page without a window; display
presentation and input latency are not included. Every machine was on AC
power and reserved for the series.

### macOS

MacBook Air M5 (10 cores, 24 GB), macOS 27.2.1, 20 December 23:31 to
21 December 00:18. Each run started with a one-minute load average below 2
(1.8 to 1.97). An unrelated browser process used about 160 % CPU throughout,
equally for both versions. Medians by order: 0.97409 with 0.2.78 first,
0.98025 with 0.2.77 first.

| Pair | First | 0.2.77 ms | 0.2.78 ms | Ratio | Load at start (0.2.77 / 0.2.78) |
| ---: | --- | ---: | ---: | ---: | ---: |
| 1 | 0.2.78 | 97.4 | 102.6 | 0.94971 | 1.81 / 1.86 |
| 2 | 0.2.77 | 100.2 | 101.7 | 0.98505 | 1.94 / 1.96 |
| 3 | 0.2.78 | 98.1 | 99.1 | 0.99001 | 1.97 / 1.88 |
| 4 | 0.2.77 | 99.8 | 102.0 | 0.97916 | 1.90 / 1.96 |
| 5 | 0.2.78 | 97.5 | 99.3 | 0.98205 | 1.85 / 2.00 |
| 6 | 0.2.77 | 98.4 | 101.4 | 0.96956 | 1.93 / 1.86 |
| 7 | 0.2.78 | 100.3 | 103.6 | 0.96835 | 1.94 / 1.93 |
| 8 | 0.2.77 | 98.7 | 97.8 | 1.00888 | 1.89 / 1.80 |
| 9 | 0.2.78 | 99.1 | 103.7 | 0.95594 | 1.96 / 2.00 |
| 10 | 0.2.77 | 97.5 | 98.8 | 0.98730 | 1.93 / 1.94 |
| 11 | 0.2.78 | 98.6 | 100.7 | 0.97887 | 1.96 / 1.86 |
| 12 | 0.2.77 | 97.1 | 98.4 | 0.98642 | 1.98 / 1.94 |
| 13 | 0.2.78 | 97.2 | 97.8 | 0.99308 | 1.92 / 1.78 |
| 14 | 0.2.77 | 98.0 | 101.1 | 0.96924 | 1.85 / 1.99 |
| 15 | 0.2.78 | 97.0 | 100.1 | 0.96842 | 1.89 / 1.98 |
| 16 | 0.2.77 | 97.3 | 100.5 | 0.96844 | 1.92 / 1.90 |
| 17 | 0.2.78 | 98.1 | 97.4 | 1.00706 | 2.00 / 1.98 |
| 18 | 0.2.77 | 98.0 | 102.6 | 0.95507 | 1.97 / 1.93 |
| 19 | 0.2.78 | 98.9 | 102.0 | 0.96932 | 2.00 / 1.95 |
| 20 | 0.2.77 | 97.8 | 99.7 | 0.98135 | 1.97 / 1.93 |

### Linux

The same Dell laptop as the Windows series: Intel Core i7-12700H, WSL2
Ubuntu 24.04.5 (kernel 6.18.58.1-microsoft-standard-WSL2), 18 logical CPUs,
21 December 02:20 to 02:38. The series started at load 0.00 with no other
build or test running; the highest load at the start of a run was 1.22.
Medians by order: 1.01370 and 1.01239. An earlier series on 20 December
(23:48 to 00:15, median 1.04161, range 0.89369–1.28917) ran while other
jobs used the machine and was discarded for that reason.

| Pair | First | 0.2.77 ms | 0.2.78 ms | Ratio | Load at start (0.2.77 / 0.2.78) |
| ---: | --- | ---: | ---: | ---: | ---: |
| 1 | 0.2.78 | 225.5 | 222.8 | 1.01201 | 0.47 / 0.00 |
| 2 | 0.2.77 | 222.4 | 216.3 | 1.02792 | 0.86 / 0.99 |
| 3 | 0.2.78 | 222.6 | 220.4 | 1.01010 | 1.00 / 0.99 |
| 4 | 0.2.77 | 223.3 | 220.6 | 1.01217 | 1.13 / 1.15 |
| 5 | 0.2.78 | 224.0 | 221.0 | 1.01332 | 1.06 / 1.09 |
| 6 | 0.2.77 | 222.7 | 219.0 | 1.01689 | 1.04 / 1.02 |
| 7 | 0.2.78 | 224.3 | 222.0 | 1.01056 | 1.01 / 1.01 |
| 8 | 0.2.77 | 226.6 | 226.5 | 1.00030 | 1.00 / 0.93 |
| 9 | 0.2.78 | 222.6 | 219.4 | 1.01493 | 1.14 / 1.04 |
| 10 | 0.2.77 | 223.3 | 222.2 | 1.00480 | 1.09 / 1.20 |
| 11 | 0.2.78 | 225.6 | 222.5 | 1.01408 | 1.02 / 1.12 |
| 12 | 0.2.77 | 224.0 | 222.1 | 1.00831 | 1.07 / 1.16 |
| 13 | 0.2.78 | 223.7 | 219.8 | 1.01788 | 1.02 / 1.03 |
| 14 | 0.2.77 | 221.4 | 218.6 | 1.01260 | 1.01 / 1.08 |
| 15 | 0.2.78 | 224.6 | 220.3 | 1.01970 | 1.03 / 1.05 |
| 16 | 0.2.77 | 221.3 | 217.8 | 1.01566 | 1.02 / 1.22 |
| 17 | 0.2.78 | 222.6 | 222.2 | 1.00167 | 1.09 / 1.14 |
| 18 | 0.2.77 | 223.1 | 223.3 | 0.99903 | 1.06 / 1.20 |
| 19 | 0.2.78 | 225.6 | 221.1 | 1.02048 | 1.08 / 1.12 |
| 20 | 0.2.77 | 222.8 | 219.3 | 1.01627 | 1.05 / 1.11 |

### Windows

Windows 11 (NT 10.0.26200) on the same laptop, 20 logical processors,
21 December 00:53 to 02:20. Each run started with at least 80 % CPU idle
over five seconds. The corpus server ran in WSL2 and was reached through
localhost forwarding, as in the earlier Windows records. Medians by order:
0.99829 and 1.00123.

| Pair | First | 0.2.77 ms | 0.2.78 ms | Ratio | CPU idle % at start (0.2.77 / 0.2.78) |
| ---: | --- | ---: | ---: | ---: | ---: |
| 1 | 0.2.78 | 1031.1 | 1050.0 | 0.98197 | 86.57 / 89.35 |
| 2 | 0.2.77 | 1037.6 | 1057.0 | 0.98172 | 88.30 / 87.39 |
| 3 | 0.2.78 | 1061.6 | 1064.5 | 0.99725 | 80.88 / 83.16 |
| 4 | 0.2.77 | 1049.8 | 1047.4 | 1.00224 | 81.39 / 89.21 |
| 5 | 0.2.78 | 1037.4 | 1039.1 | 0.99840 | 88.25 / 89.37 |
| 6 | 0.2.77 | 1038.3 | 1030.1 | 1.00791 | 86.62 / 89.12 |
| 7 | 0.2.78 | 1030.7 | 1037.5 | 0.99343 | 87.57 / 88.26 |
| 8 | 0.2.77 | 1028.1 | 1027.6 | 1.00057 | 90.52 / 87.49 |
| 9 | 0.2.78 | 1029.0 | 1045.5 | 0.98422 | 88.73 / 88.36 |
| 10 | 0.2.77 | 1032.4 | 1047.1 | 0.98598 | 88.59 / 89.39 |
| 11 | 0.2.78 | 1027.8 | 1029.7 | 0.99818 | 87.52 / 85.59 |
| 12 | 0.2.77 | 1035.5 | 1033.5 | 1.00190 | 86.18 / 88.96 |
| 13 | 0.2.78 | 1039.7 | 1029.9 | 1.00953 | 85.75 / 87.74 |
| 14 | 0.2.77 | 1049.8 | 1034.5 | 1.01481 | 86.38 / 87.77 |
| 15 | 0.2.78 | 1027.1 | 1025.3 | 1.00178 | 89.30 / 82.51 |
| 16 | 0.2.77 | 1052.3 | 1035.8 | 1.01600 | 87.63 / 89.61 |
| 17 | 0.2.78 | 1034.0 | 1032.7 | 1.00122 | 86.30 / 87.24 |
| 18 | 0.2.77 | 1031.5 | 1036.3 | 0.99537 | 83.33 / 88.52 |
| 19 | 0.2.78 | 1040.3 | 1037.8 | 1.00239 | 86.32 / 87.29 |
| 20 | 0.2.77 | 1029.5 | 1031.0 | 0.99853 | 87.93 / 84.74 |
