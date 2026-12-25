# Compact tension bearing check

A lower bearing flat prevents motion along y and the upper bearing flat carries the force P. The short back guide prevents rigid rotation. Square holes model the bearing positions. Explicit pin contact and friction are outside the test. The square holes span x = −0.25a to 0.25a. Their vertical centres are ±0.55a. The outer bearing faces are at ±0.80a. Grade to 0.025a near the tip and sample at 0.15a and 0.30a.

The compact tension geometry function at a/W = 0.5 is (2+x)(0.886+4.64x−13.32x²+14.72x³−5.6x⁴)/(1−x)^(3/2). Multiply by P/(B sqrt(W)). Plane strain gives G = (1−ν²)K²/E. The analytical formula uses the width and force line. Preserve the original 8% relative bound. Project licence.

An early mesh used interior faces as guides. A coarse mesh gave 0.608 MPa sqrt(m) against 0.683 MPa sqrt(m). Two applied force patches then failed moment equilibrium. Moving the lower contact to a bearing support fixed that balance. Uniform fine spacing exhausted solver memory. Local refinement with bearing positions set by the coupon dimensions kept the original resource grant and the original tolerance.
