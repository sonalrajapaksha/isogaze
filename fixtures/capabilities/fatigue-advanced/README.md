# Weld hot-spot fatigue probability basis

All five reference cases in this folder verify the implemented weld hot-spot equation `N = 2,000,000 × (FAT / Δσ_eff)^m × 10^(−z_p × s_log10)` with synthetic median inputs (`m = 3`, `s_log10 = 0.1`, `p = 0.95`, `z_0.95 = 1.6448536`).

Each `weld_class_fat_mpa` value here is treated as a **synthetic median** (50% survival) stress range at two million cycles before applying the log10-life scatter reduction for 95% survival. Published IIW or Eurocode FAT design classes already incorporate a survival allowance (typically 95% survival at 75% confidence); callers supplying a published design class must not apply an additional survival scatter reduction on top of it. The verification claim covers the implemented equation with synthetic inputs only.
