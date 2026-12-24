# Two-engine steady conduction comparison

A homogeneous one-metre slab has opposite faces held at 300 K and 400 K and insulated sides. The exact steady solution is linear through the slab. The four midplane nodes must each be within 0.001 K of 350 K. Both decks use the same two linear hexahedra, conductivity and temperature boundaries. Fixture data are CC0-1.0.

Run `python3 write_slab.py <staging>` to create both decks. Run CalculiX with `ccx -i slab` from the `calculix` directory and Elmer with `ElmerSolver` from the `elmer` directory. Use a network-disabled solver container with the verified engine files mounted read-only and the generated case directories as private staging. Run `python3 check_slab.py <staging>` after both processes finish.

This fixture compares the external programs directly.

Both Linux Arm64 engines returned 350 K at all four midplane nodes. The Elmer 9.0 receipt is `ee241e8ca39cf09c01b01eeaa36ca5e5dc29d68e56b35438ca595ad3062cfee8`. The CalculiX 2.23 receipt is `59111c7f0b7a40519f506c76c90320ad6202783bbdc51f83ea2ad22dc2fafc20`.
