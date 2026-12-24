# Partial yielding in a circular shaft with a bonded loading grip

A shaft of radius 0.025 m and length 0.1 m is fixed at its bottom. A bonded elastic extension of length 0.025 m with the same elastic constants carries the applied moment of 3295.06884503 N·m. Its elastic traction distributes the moment before it reaches the plastic part. The original half-radius input would require 3,660.662779 N·m against a fully plastic torque of 3,778.748675 N·m. The larger elastic core keeps the prescribed torque below 95% of that limit. The analytical check uses the tangential motion at the outer edge of the shaft halfway along its plastic material, one diameter from either end of that material.

For an elastic core radius c = 0.8R, the shear stress is τy min(r/c, 1) with τy = σy/√3. Integrating 2πr²τ over the radius gives T = (2π/3) τy R³ (1 − (c/R)³/4). The applied moment is 87.2% of the fully plastic torque. The twist per unit length is τy/(Gc), so the transverse displacement at (R,0,L/2) is R L τy/(2Gc). The independent radial quadrature checks the torque and recovers the elastic core radius from it. The equivalent stress at the yielded rim is σy.

The comparison assumes small strains, ideal plasticity, a circular section and Saint-Venant torsion away from the ends. It excludes collapse and rotation of the loaded grip as a reference. The relative tolerance is 3%. License CC0-1.0.

## Independent elastic check and two axial meshes

At half first-yield torque the applied nodal moment is 1,417.030753 N·m. Summing x Fy − y Fx over the fixed nodes in CalculiX’s force field gives −1,417.030598 N·m. The long model overestimated midspan twist by 1.20%. The short model with four core and four rim divisions and sixteen axial divisions gives 70.3391 µm against 70.33176 µm, a 0.0104% difference.

For the loaded shaft, 12 body divisions plus three grip divisions gave 176.604 µm. The 16 plus four mesh gave 176.539 µm. The benchmark checks the 12 plus three model. Both runs used the same analytical displacement and tangential probe. The original square-core corners reach the 0.5 distortion limit before the load is applied, and the deformed mesh check failed on them. These measurements describe that mesh before corner rounding.
