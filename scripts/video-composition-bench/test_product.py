"""Known positions distinguish a drifting mark from an unchanged picture."""

import unittest

import numpy as np

from product import measure
from signals import CLIP, H, W


class ProductTest(unittest.TestCase):
    def test_product_drift_and_missing_shots(self):
        target = np.zeros((CLIP, H, W, 3), dtype=np.uint8)
        self.assertEqual(measure(target, target)["brand_mae"], 0)
        wrong = target.copy()
        wrong[7, 260:270, 490:510] = 255
        self.assertEqual(measure(target, wrong)["worst_brand_frame"], 7)
        self.assertGreater(measure(target, wrong)["brand_mae"], 0)
        with self.assertRaises(ValueError):
            measure(target, target[:-1])


if __name__ == "__main__":
    unittest.main()
