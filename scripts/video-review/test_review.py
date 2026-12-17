import unittest
import json
import tempfile
from pathlib import Path
from unittest.mock import patch
from decimal import Decimal

import review


def fixture():
    rows = []
    for arm in review.ARMS:
        rows.append({
            "group": "glass", "arm": arm, "capUsd": "1.00", "seconds": 15,
            "reference": "product.png", "brief": "Keep the label", "elapsed": 45,
            "interventions": 1, "film": "C",
            "shots": [[
                {"id": "A", "state": "ok", "usd": "0.25", "estimate": "0.20"},
                {"id": "B", "state": "ok", "usd": "0.25", "estimate": "0.20", "selected": True},
            ], [{"state": "failed", "usd": "0.10", "estimate": "0.10"},
                {"id": "D", "state": "ok", "usd": "0.15", "estimate": "0.15", "selected": True}]],
        })
    return {"batch": "session", "runs": rows, "ids": list("ABCD"), "simulated": True}


def ballot(name):
    return {"batch": "session", "reviewer": name, "independent": True,
            "ratings": [{"id": label, **dict.fromkeys(review.FIELDS, 1 if label == "A" else 4)}
                        for label in "ABCD"]}


class Scoring(unittest.TestCase):
    def test_not_yet_submitted_is_not_a_failed_campaign(self):
        data=fixture()
        data["ids"]=[]
        for row in data["runs"]:
            row.update(shots=[[{"state":"missing"}]], film=None)
        for arm in review.score(data,[])["arms"].values():
            self.assertEqual(arm["submittedShots"],0)
            self.assertIsNone(arm["firstPassRate"])
            self.assertIsNone(arm["filmPassRate"])
            self.assertIsNone(arm["discardRate"])

    def test_no_playable_output_is_reported_without_inventing_votes(self):
        data=fixture()
        data["ids"]=[]
        for row in data["runs"]:
            row["shots"]=[[{"state":"failed","usd":"0.2","estimate":"0.17"}]]
            row["film"]=None
        report=review.score(data, [])
        self.assertEqual(report["reviewers"],0)
        for row in report["arms"].values():
            self.assertEqual(row["qualifiedFilms"],0)
            self.assertIsNone(row["usdPerQualifiedSecond"])
            self.assertEqual(row["failedRequests"],1)
            self.assertEqual(row["usd"],"0.2")

    def test_public_bundle_contains_no_cost_or_method_and_failed_inputs_are_retained(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            (root/"ref.png").write_bytes(b"png")
            (root/"shot.mp4").write_bytes(b"original")
            data = fixture()
            for row in data["runs"]:
                row["reference"]="ref.png"
                row["brief"]="show </script> safely"
                row["film"]="shot.mp4"
                row["shots"]=[[{"state":"failed","usd":"0.1","estimate":"0.1"},
                               {"state":"ok","usd":"0.2","estimate":"0.2","path":"shot.mp4","selected":True}]]
                for attempt in row["shots"][0]:
                    attempt.update(model="private-model", version="v1", prompt="private-prompt",
                                   parameters={"resolution":"480p"},goal="glass")
            (root/"trial.json").write_text(json.dumps(data))
            def fake(source, target, seconds):
                target.write_bytes(b"normalized")
            with patch.object(review, "render", fake):
                review.prepare(root/"trial.json", root/"result", "const d=__OFOX_REVIEW_DATA__")
            html=(root/"result/public/index.html").read_text()
            for value in ("private-model", "private-prompt", "</script>", "0.2", "baseline", "professional", "shot.mp4"):
                self.assertNotIn(value, html)
            key=json.loads((root/"result/private.json").read_text())
            self.assertEqual(len(key["ids"]),3)
            self.assertEqual(key["runs"][0]["shots"][0][0]["state"],"failed")
            self.assertRaises(ValueError, review.local_file, root, "../secrets")
            data["runs"][0]["shots"][0][1]["selected"] = "false"
            (root/"trial.json").write_text(json.dumps(data))
            with patch.object(review, "render", fake):
                self.assertRaises(ValueError, review.prepare, root/"trial.json", root/"invalid",
                                  "__OFOX_REVIEW_DATA__")
            self.assertFalse((root/"invalid").exists())

    def test_counts_all_attempts_and_failures_and_only_usable_finished_seconds(self):
        report = review.score(fixture(), [ballot("r1"), ballot("r2")])
        self.assertTrue(report["simulated"])
        for row in report["arms"].values():
            self.assertEqual((row["firstPassed"], row["shots"], row["attempts"]), (0, 2, 4))
            self.assertEqual((row["recovered"], row["repairAttempts"], row["finalPassed"]), (2, 2, 2))
            self.assertEqual(row["discardRate"], 0.5)
            self.assertEqual(row["qualifiedSeconds"], 15)
            self.assertEqual(Decimal(row["usd"]), Decimal("0.75"))
            self.assertEqual(Decimal(row["usdPerQualifiedSecond"]), Decimal("0.05"))
            self.assertEqual(Decimal(row["priceErrorUsd"]), Decimal("0.10"))

    def test_no_winner_on_tie_missing_receipt_or_missing_delivery(self):
        data = fixture()
        votes = [ballot("one"), ballot("two")]
        votes[1]["ratings"][2]["publish"] = 1
        data["runs"][0]["shots"][1][0]["usd"] = None
        data["runs"][1]["film"] = None
        data["runs"][1]["shots"][0] = [{"state":"missing"}]
        result = review.score(data, votes)["arms"]
        for row in result.values():
            self.assertEqual(row["qualifiedSeconds"], 0)
            self.assertIsNone(row["usdPerQualifiedSecond"])
        self.assertIsNone(result[review.ARMS[0]]["usd"])
        self.assertEqual(result[review.ARMS[1]]["missingShots"], 1)
        self.assertEqual(result[review.ARMS[1]]["missingFilms"], 1)

    def test_stale_failed_ids_never_qualify_and_price_errors_do_not_cancel(self):
        data = fixture()
        group=data["runs"][0]
        group["shots"][1]=[{"state":"missing"}]
        group["shots"][0][0].update(state="failed",id="B",estimate="0.30")
        row=review.score(data,[ballot("anon")])["arms"][review.ARMS[0]]
        self.assertEqual(row["firstPassed"],0)
        self.assertEqual(row["qualifiedSeconds"],0)
        self.assertEqual(row["pairedPrices"],2)
        self.assertEqual(Decimal(row["absolutePriceErrorUsd"]),Decimal("0.10"))
        self.assertEqual(Decimal(row["overEstimateUsd"]),Decimal("0.05"))
        self.assertEqual(Decimal(row["underEstimateUsd"]),Decimal("0.05"))

    def test_rejects_incomplete_or_invalid_ballots_and_unequal_inputs(self):
        for votes in [[], [ballot("a"), ballot("a")]]:
            with self.assertRaises(ValueError):
                review.score(fixture(), votes)
        for field, value in [("batch", "wrong"), ("independent", False), ("ratings", [])]:
            vote = ballot("anon")
            vote[field] = value
            with self.assertRaises(ValueError):
                review.score(fixture(), [vote])
        for field, value in [("publish", 0), ("composition", True), ("id", "D")]:
            vote = ballot("anon")
            vote["ratings"][0][field] = value
            with self.assertRaises(ValueError):
                review.score(fixture(), [vote])
        for field, value in [("capUsd", "0.1"), ("reference", "b.png"), ("seconds", 10), ("arm", review.ARMS[1])]:
            data = fixture()
            data["runs"][0][field] = value
            with self.assertRaises(ValueError):
                review.score(data, [ballot("anon")])


if __name__ == "__main__":
    unittest.main()
