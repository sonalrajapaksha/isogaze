# Square cavity at Rayleigh number 1,000,000

The differentially heated square cavity has adiabatic upper and lower walls and symmetry through its depth. The Prandtl number is 0.71. The length and temperature difference in the case give Rayleigh number 1,000,000. The hot-wall mean Nusselt number is 8.8 in Table I, with a predeclared relative tolerance of 2%. [de Vahl Davis, 1983](https://doi.org/10.1002/fld.1650030305)

The case and generated mesh request are CC0-1.0. The reference is a cited numerical value.

The 96 × 96 mesh clusters cells near the walls. The pressure equation uses GAMG with the same linear tolerance as the smaller cavities. The 3,000-iteration solve finished in 143 seconds. Its Nusselt number was 8.838850 against 8.800000, and all verification checks passed within the fixed tolerances.
