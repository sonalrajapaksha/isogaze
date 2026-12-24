# Three products made by an agent

An agent designed these products from a request in words and an empty project. It built, solved and proposed every shape with the MCP tools of Isogaze. It had one help from outside: for the pump and for iteration 20 of the bracket it tried mesh sizes with a script of its own, because a failed mesh in Isogaze costs an iteration. See [Modelling a part with an agent](../../docs/agent/modelling.md).

| File | Content |
| --- | --- |
| `request.txt` | The request in words |
| `requirements.json` | The limits, written before the first solve and never changed |
| `setup.json` | The load case, the places of loads and supports, and the zone around the supports that is not judged |
| `record/calls.jsonl` | Every call and every answer, in order, with the failures |
| `record/review.json` | Decision on the original proposal of the pump or enclosure, with the reason |
| `mesh-review/` | Independent mesh attempts for the enclosure and the corrected pump, including the unsuccessful settings |
| `record/N.json` | Iteration N as the draft recorded it |
| `pump/record/pump_closed/` | The second draft of the pump. `pump/setup.json` is its load case. The first one is in `pump/record/draft.json` |

The agent was Claude Opus 5.6 in the role of the designer. It ran on 25 December 2026 on a computer with 8 GB of memory, where one solve got 414 to 621 MiB. The budget of each draft was 32 iterations and 1,800 s of solve time.

Isogaze itself was still being built during these runs. Several early failures are faults of Isogaze that the runs brought to light. Later iterations ran with the corrected program, so the records do not come from one version.

A review of Isogaze on the same day made the rules for a proposal stricter. The records are unchanged, so a few of them say `meets_requirements` where the present program would not. This is the state under the present rules:

| Product | State |
| --- | --- |
| Bracket | Iteration 17 qualifies against 16. Every judged result changed by less than 1% |
| Enclosure | **Rejected p-0001** from iteration 9. The shape in iteration 8 passed a second mesh comparison. A new proposal is needed |
| Pump | **Rejected p-0001** for missing pressure. Corrected p-0002 from iteration 11 of `pump_closed` has only one usable mesh and does not qualify |

No engineer has approved any of them. The review decisions below apply to the recorded proposals. The original transcripts remain unchanged.

## Mesh review

We used the original single-mesh modelling tool to run each setting separately. We kept the part, load case, material, requirements and safety factors fixed. The automatic retry after a poor mesh uses the same setting with a smaller size. The product regression test compares the [enclosure records](enclosure/mesh-review/) with iteration 8 and checks the three [pump attempts](pump/mesh-review/) against iteration 11. The new records start at zero. Every mesh kept the original quality limits.

| Part | Size, mm | Edges per turn | Result |
| --- | ---: | ---: | --- |
| Enclosure | 5.7 | 12 | 22,193 cells. Docker stopped the solver at its 477 MiB allowance |
| Enclosure | 6.2 | 12 | 18,941 cells. Stress 3.050 MPa, displacement 0.709165 mm and mass 204.249 g |
| Pump | 5.0 | 14 | After a retry at 3.75 mm the minimum scaled Jacobian was 0.16675 |
| Pump | 5.3 | 14 | After a retry at 3.975 mm the minimum scaled Jacobian was 0.17226 |
| Pump | 4.9 | 14 | After a retry at 3.675 mm the minimum scaled Jacobian was 0.13766 |

For the enclosure, stress changed by 0.767%, displacement by 0.052% and mass by less than 0.001% relative to the mesh with more cells. The two meshes are close in cell count. This comparison passes the 5% rule and gives limited evidence about much finer meshes. For the pump, every retry missed the required scaled Jacobian of 0.2. The 23,810-cell solve remains the only usable result for the corrected shape.

## Bracket

The request asks for the lightest bracket that holds 50 kg.

| Iteration | Change | Mesh size | Stress, 92 MPa allowed | Sag, 0.3 mm allowed | Mass |
| ---: | --- | ---: | ---: | ---: | ---: |
| 5 | Plate and flat arm | 3.3 mm | 439.0 MPa | 6.06 mm | 71.9 g |
| 8 | Narrower arm with a rib, joint rounded | 2.1 mm | 144.0 MPa | 0.501 mm | 75.3 g |
| 9 | Rib ends in a step beside the hole, plate 5 mm | 5 mm | 99.8 MPa | 0.354 mm | 87.9 g |
| 10 | Arm 5 mm, rib deeper | 5 mm | 86.3 MPa | 0.268 mm | 92.7 g |
| 11 | Waist in the plate, rounding 4 mm | 3.75 mm | 81.3 MPa | 0.268 mm | 84.5 g |
| 12 | Rib 3 mm, arm narrower in its middle | 5 mm | 82.4 MPa | 0.292 mm | 78.1 g |
| 14 | The same shape as 12 | 4 mm | 96.8 MPa | 0.293 mm | 78.1 g |
| 15 | End of the rib sloped, rib 3.5 mm | 4 mm | 112.2 MPa | 0.292 mm | 79.8 g |
| 16 | Shape 12 with an arm of 6 mm, rib 3.5 mm, plate 4.7 mm | 4 mm | 85.0 MPa | 0.252 mm | 81.1 g |
| **17** | **The same shape as 16** | 3.5 mm | **85.8 MPa** | **0.253 mm** | **81.1 g** |
| 18 | Rib 3 mm, plate 4.6 mm, arm narrower | 4 mm | 86.8 MPa | 0.277 mm | 76.7 g |
| 20 | The same shape as 18 | 3.6 mm | 95.3 MPa | 0.277 mm | 76.7 g |

Iteration 12 met every requirement on its mesh, but the same shape failed on a finer one. The stress at the end of the rib rose by 17%, and the sag by 0.5%. After that, a shape had to hold on two meshes. Iteration 18 did not. **Iteration 17 is the proposal.** It is the lightest shape that this run found and checked, and not a proven minimum.

The slope in iteration 15 was a wrong idea. The end of the rib took the load closer to the hole, and the stress rose. In iteration 16 a thicker arm spreads the load, and the highest stress lies in the smooth rounding at the plate. The end of the rib still has a sharp inner edge under the arm. An engineer should look at it before the part is made.

Iterations 0 and 1 failed on a feature name with a hyphen, 3 and 6 on distorted cells, 4 on the solver input, and 7 on memory. Iterations 13 and 19 were checks on finer meshes that ran out of memory.

![First shape and its stress](pictures/bracket-5.png)

![Shape of iteration 17 and its stress](pictures/bracket-17.png)

## Enclosure

An assembly of a base, a lid, a fan and a board, joined by mates. **Rejected p-0001** from iteration 9. Its requested finer solve with 30,906 cells ran out of memory. Iteration 8 has the same part and 18,553 cells. Its values below now have a second mesh for comparison.

| Quantity | Result | Allowed |
| --- | ---: | ---: |
| Stress | 3.1 MPa | 22.5 MPa |
| Movement of the lid | 0.71 mm | 1.5 mm |
| Mass | 204 g | 300 g |

- The first design had walls of 2 mm and 138 g. No mesh for it fitted into the memory, so the walls became 3 mm. The mass comes from the limit of the computer, not from the load.
- The fan opening became 30 mm instead of 36 mm, and feet and posts became square, because the thin round places had no good mesh.
- The screw holes of the board are left out of the solved shape.

![Stress of the enclosure](pictures/enclosure-8.png)

## Pump

An assembly of a casing, a cover, a shaft and an impeller, joined by mates. The parts count as bonded, so the model has no bearing play and no screws.

The first draft `pump` has a mistake in its load case, made by the agent. The 3 bar act only on the round wall of the chamber and not on its two flat ends. Its iteration 11 met every requirement and became a proposal, and the agent saw the mistake only after that. **Rejected p-0001** for the missing pressure on both end faces. Its record stays here as an example of what to look for: Isogaze cannot know that a face is missing.

The second draft `pump_closed` puts the pressure on all three faces, with the same requirements. Its iteration 11 is p-0002. Its one passing mesh is insufficient under the present rule.

| Draft and iteration | Pressure on | Root of the hub | Stress, 82.5 MPa allowed | Movement, 0.1 mm allowed | Mass, 1.6 kg allowed |
| --- | --- | --- | ---: | ---: | ---: |
| `pump` 11 | Round wall only, wrong | Sharp | 21.0 MPa | 0.065 mm | 760 g |
| `pump_closed` 1 | All three faces | Sharp | 30.0 MPa | 0.075 mm | 768 g |
| **`pump_closed` 11** | All three faces | Rounding of 9 mm | **22.2 MPa** | **0.056 mm** | **773 g** |

Isogaze reported that iteration 1 of `pump_closed` meets every requirement. Its highest stress lies 1.5 mm from the sharp inner edge between hub and cover, and at such an edge the stress keeps rising with finer cells. The program that ran it did not yet look beside an edge. The present one does, with a reach of a third of the mesh size, which is 1.6 mm here. That is why the hub got a rounding.

Iterations 5 to 9 failed on distorted cells or on memory. A change in Isogaze that saved time had also taken away one mesh optimisation, and draft shapes that had worked before kept one bad cell. Isogaze now does this step again when a mesh misses its limits. Iteration 10 had a good mesh and too little free memory. Iteration 11 is the same input at a moment with more memory.

- The bending stress in the free shaft end is 19.9 MPa by hand, for 200 N at 40 mm from the hub.
- The blades became straight and 6 mm thick, the outlet became a square block, and the screw holes of the foot are left out, because the first shapes had no good mesh. Iterations 2 to 10 of the first draft show this.
- The pressure on the small end of the shaft, about 60 N, is left out.
- Three more settings gave no usable second result. The effect of the mesh size is still unknown.

![Stress of the pump](pictures/pump.png)
