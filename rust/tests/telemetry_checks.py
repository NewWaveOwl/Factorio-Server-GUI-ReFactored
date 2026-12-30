"""Game-free regressions for the opt-in M6 acceptance tools."""
import unittest

from m6.check_journey import verify
from telemetry_lab import timings


class Acceptance(unittest.TestCase):
    def test_timing_column_order_warmup_and_nearest_rank(self):
        log = ["run 1:", "tick,timestamp,wholeUpdate,gameUpdate"]
        for i, ms in enumerate([500, *range(20, 0, -1)]):
            log.append(f"t{i},0,{ms * 1000000},0")
        self.assertEqual(timings("\n".join(log), 1, 20),
                         {"updates": 20, "median_ms": 10.5, "p95_ms": 19.0})

    def test_missing_duplicate_and_truncated_updates(self):
        for rows in (["t0,1"], ["t0,1", "t0,1"], ["t1,1", "t2,1"], ["t0,1", "t1,0"]):
            with self.subTest(rows=rows), self.assertRaises(ValueError):
                timings("\n".join(["tick,wholeUpdate", *rows]), 0, 2)

    def test_physical_position_chart_and_counters_must_agree(self):
        reference = dict(tick=600, surface="orbit", x=-1, y=9, center="~",
                         made=10, used=4, water=20, research="automation", iron=42)
        chart = dict(x=-72, y=-56, cells="." * 144 + "~" + "." * 144)
        area = dict(force="crew", surface="orbit", chart=chart,
                    flows=[dict(kind="item", name="iron-plate", made=10, used=4),
                           dict(kind="fluid", name="water", made=20)],
                    deposits=[dict(name="iron-ore", count=42)])
        frame = dict(tick=600, stats_tick=600, areas=[area],
                     research=[dict(force="crew", current="automation")],
                     players=[dict(force="crew", surface="orbit", x=-1, y=9)])
        self.assertTrue(verify(frame, reference))
        for key, value in [("made", 11), ("x", 1), ("center", "."), ("tick", 1200)]:
            with self.subTest(key=key), self.assertRaises(ValueError):
                verify(frame, dict(reference, **{key: value}))
        chart["x"] = -64
        with self.assertRaises(ValueError):
            verify(frame, reference)


if __name__ == "__main__":
    unittest.main()
