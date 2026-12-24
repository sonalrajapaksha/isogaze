# Seeded mistake: model of another length

The drawing says 0.9 m and the modelled part is 1.0 m long. The length in the hand formula disagrees with the distance between the two loaded faces of the mesh.

The first run expected the check `fea.reference-comparison` to find this. The case was refused earlier, before the solver started, with "reference.length_m does not describe this case". The expected finding was changed to `refusal`, because a refusal before the solve is the stronger answer.

The geometry and the case are our own work, under the licence of this repository.
