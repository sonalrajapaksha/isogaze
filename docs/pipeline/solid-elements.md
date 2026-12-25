# Solid element order

A version 3 elastic body may request `"solid_order": 1` for eight-node bricks or `"solid_order": 2` for twenty-node bricks and ten-node tetrahedra. Match the connectivity to the order. One solid mesh has a single order. The static connector verifies the mesh against the body declaration before solving. A wrong order needs a new mesh. The registry records these explicit choices under `solid-elements`.

For the guided patch tests, hold x at the left end, y on the bottom and z on the back. The lateral strains remain free. Uniform traction P/A then gives a uniform stress and extension PL/(EA) even near incompressibility. These are constant-strain patches. They cannot establish the absence of locking under a general nonuniform constraint. An excessively stiff result in bending needs a comparison between orders and across thickness refinements.

The cantilevers use a transverse end force of 100 N. The reference sums PL³/(3EI) and PL/(κGA) with κ = 5/6. Compare mean end motion within 4%. The three sizes give a minimum required order of 1.3 against successive differences. Uniform strain has no measurable truncation error. The patch tolerances are 0.01% on extension and 0.1% on stress.

The 40 × 8 × 8 quadratic bending case exceeded the container memory allowance on the first run. The replacement quadratic meshes use 5 × 1 × 1, 10 × 2 × 2, and 20 × 4 × 4. The linear family uses 10 × 2 × 2, 20 × 4 × 4, and 40 × 8 × 8. The first 20 CalculiX reference cases passed these bounds with largest relative error 0.0232% or less. The connection to the registry uses the declared order and checks actual element connectivity before staging the input.

Run `isogaze capability check solid-elements` for all orders. The three refusal cases declare the opposite order on each mesh family and omit the constraint in the load direction. CalculiX 2.23 passed the 20 reference comparisons and the registry detected all three mistakes. The verified range is limited to these brick families, loading types and material parameters.
