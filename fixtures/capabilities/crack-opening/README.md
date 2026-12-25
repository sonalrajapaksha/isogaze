# Opening and energy consistency

The guided centre plates use independent meshes for intensity and energy. For each material, multiply the squared measured mode I intensity of the plate by (1−ν²)/E and compare it to the energy from the refined opening field in the release case. Use SI units. The values below come from the CalculiX cases in evidence.json.

| Material | Coarse K converted to G in J/m² | Refined G in J/m² | Absolute difference divided by refined G |
| --- | ---: | ---: | ---: |
| Aluminium | 3.77374 | 4.13609 | 8.76% |
| Brass | 0.712661 | 0.780720 | 8.72% |
| Glass | 0.625181 | 0.684184 | 8.62% |
| Steel | 0.136409 | 0.149336 | 8.66% |
| Titanium | 41.5295 | 45.5385 | 8.80% |

The coarser intensity underpredicts the opening. Squaring that estimate increases its relative error. This table checks the units, plane strain conversion and mesh sensitivity. Both outputs use displacement correlation, which leaves a domain-integral comparison open. The separate analytical limits in the cases determine acceptance.

On the single edge geometry the coarse intensity converts to 1.11381 J/m² against 1.17630 J/m² on the locally refined release mesh, a 5.31% difference. The compact coupon gives 1.84193 J/m² against 1.96850 J/m², a 6.43% difference. The edge fraction is one half. The compact load acts at the bearing centreline one half width behind the tip. The two compact meshes use different bearing flats, so their difference also includes sensitivity to the contact idealisation.
