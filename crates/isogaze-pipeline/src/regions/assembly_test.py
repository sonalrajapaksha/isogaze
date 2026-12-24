import math
import sys
import unittest

sys.path.insert(0, "/input")
import assembly

gmsh = assembly.gmsh
occ = assembly.occ


class AssemblyTests(unittest.TestCase):
    def setUp(self):
        gmsh.initialize(["gmsh", "-nopopup"], readConfigFiles=False)
        gmsh.option.setNumber("General.Terminal", 0)
        gmsh.option.setNumber("General.NumThreads", 1)

    def tearDown(self):
        gmsh.finalize()

    def test_touching_rings_without_grid_samples(self):
        def tube(z):
            outer = occ.addCylinder(0, 0, z, 0, 0, 0.01, 0.01)
            inner = occ.addCylinder(0, 0, z, 0, 0, 0.01, 0.00999)
            return occ.cut([(3, outer)], [(3, inner)])[0][0][1]

        bodies = {"a": tube(0), "b": tube(0.01)}
        occ.synchronize()
        faces = {str(tag): tag for _, tag in gmsh.model.getEntities(2)}
        report = assembly.contacts({"touch_m": 1e-6, "reach_m": 1e-6}, bodies, faces)
        pairs = report["contacts"][0]["pairs"]
        self.assertEqual(len(pairs), 1)
        self.assertTrue(pairs[0]["area_is_exact"])
        self.assertAlmostEqual(pairs[0]["area_m2"], math.pi * (0.01**2 - 0.00999**2), places=12)

    def test_each_leaking_cavity_is_searched(self):
        box = occ.addBox(-3, -1, -1, 6, 2, 2)
        holes = [occ.addCylinder(x, 0, -0.6, 0, 0, 2, 0.5) for x in (-1.5, 1.5)]
        holes.extend(occ.addCylinder(x, 0, -1.5, 0, 0, 1.2, 0.12) for x in (-1.5, 1.5))
        solid = occ.cut([(3, box)], [(3, hole) for hole in holes])[0]
        caps = [occ.addDisk(x, 0, 1, 0.5, 0.5) for x in (-1.5, 1.5)]
        outer = occ.addBox(-3.5, -1.5, -1.5, 7, 3, 3)
        _, origins = occ.fragment([(3, outer)], solid + [(2, cap) for cap in caps])
        occ.synchronize()
        outside = next(tag for dim, tag in origins[0] if (dim, tag) not in origins[1])
        openings = {str(i): [tag for dim, tag in group if dim == 2] for i, group in enumerate(origins[-2:])}
        leaks, complete = assembly.leaks(outside, openings, [0, 0, 0], 0.19)
        self.assertTrue(complete)
        self.assertEqual({math.copysign(1, leak["place_m"][0]) for leak in leaks}, {-1, 1})


unittest.main()
