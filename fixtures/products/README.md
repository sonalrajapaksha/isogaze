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
| `qualified/` | The draft that passes the present rules on two measured meshes, with every call. The local folder is removed from the paths |
| `finer-mesh/` | The drafts that tried to qualify each product on two meshes, one folder for each draft, with every call and failure |
| `pump/record/pump_closed/` | The second draft of the pump. `pump/setup.json` is its load case. The first one is in `pump/record/draft.json` |

The agent was Claude Opus 5.6 in the role of the designer. It ran on 25 December 2026 on a computer with 8 GB of memory, where one solve got 414 to 621 MiB. The budget of each draft was 32 iterations and 1,800 s of solve time.

Isogaze itself was still being built during these runs. Several early failures are faults of Isogaze that the runs brought to light. Later iterations ran with the corrected program, so the records do not come from one version.

A review of Isogaze on the same day made the rules for a proposal stricter. The records are unchanged, so a few of them say `meets_requirements` where the present program would not. This is the state under the present rules:

| Product | State |
| --- | --- |
| Bracket | **Qualified.** Proposal p-0001 of the draft `qualified`. Iterations 16 and 17 of the first draft stay unqualified, because they refined by only 1.086× at the stress peak |
| Enclosure | **Not qualified.** p-0001 from iteration 9 is rejected. The last shape has no sharp corner at its highest stress, but no second mesh of it was solved |
| Pump | **Not qualified.** p-0001 is rejected for missing pressure, and p-0002 has only one mesh. A finer mesh now works, but the estimated remaining error of the movement stays above 5% |

Qualified means that the draft accepted the design as a proposal after the mesh check. No engineer has approved any of them. The review decisions below apply to the recorded proposals. The original transcripts remain unchanged.

## Mesh review

We used the original single-mesh modelling tool to run each setting separately. We kept the part, load case, material, requirements and safety factors fixed. The automatic retry after a poor mesh uses the same setting with a smaller size. The product regression test compares the [enclosure records](enclosure/mesh-review/) with iteration 8 and checks the three [pump attempts](pump/mesh-review/) against iteration 11. The new records start at zero. Every mesh kept the original quality limits.

| Part | Size, mm | Edges per turn | Result |
| --- | ---: | ---: | --- |
| Enclosure | 5.7 | 12 | 22,193 cells. Docker stopped the solver at its 477 MiB allowance |
| Enclosure | 6.2 | 12 | 18,941 cells. Stress 3.050 MPa, displacement 0.709165 mm and mass 204.249 g |
| Pump | 5.0 | 14 | After a retry at 3.75 mm the minimum scaled Jacobian was 0.16675 |
| Pump | 5.3 | 14 | After a retry at 3.975 mm the minimum scaled Jacobian was 0.17226 |
| Pump | 4.9 | 14 | After a retry at 3.675 mm the minimum scaled Jacobian was 0.13766 |

### Measured refinement review

This review covers the first drafts. None of those three designs qualifies. The archives contain surface triangles and summary evidence. We regenerated volume meshes and solved at the recorded bracket and enclosure settings to recover the cells meeting the peaks. The linked records include node coordinates, incident tetrahedron corners and mesh digests. The local size is the edge of a regular tetrahedron of the same mean corner volume. Ratios run from the coarser displacement patch to the finer one. Every ratio must reach 1.3 before the error estimate can qualify the design.

- [Bracket](bracket/local-review/measurements.json). The two solves reproduced 13,778 and 19,558 cells. Stress spacing fell from 1.114 to 1.025 mm (1.086×), displacement spacing from 2.989 to 2.491 mm (1.200×). The changes were 0.899% and 0.234%. First-order extrapolation estimates 10.41% and 1.17% remaining respectively, with too little separation for reliable inference. At 5.5 and 5.0 mm with 10 edges per turn the minimum scaled Jacobians were 0.15275 and 0.12888. Both settings failed before a solve.
- [Enclosure](enclosure/local-review/measurements.json). The 6.2 mm setting reproduced 18,941 cells. The 6 mm replay produced 19,672 cells, so the original 18,553-cell result still has no measured comparison. Displacement spacing fell from 5.168 to 5.049 mm (1.024×), while stress spacing grew from 2.765 to 2.824 mm (0.979×). Displacement changed by 0.168% with an estimated 7.13% remaining. Stress changed by 0.626% with no fine estimate in this direction. At 9.5 mm with 8 edges per turn and 8.2 mm with 12 the minimum Jacobians were 0.05147 and 0.14266. Both exceeded the distortion limit as well.
- [Pump](pump/local-review/measurements.json). Replaying the three retry sizes identified 19, 14 and 26 cells below 0.2. The file lists every failing cell by zero-based connectivity index, node numbers, centre in mm and Jacobian factors. The middle replay has 31,343 cells compared with 31,347 originally. Its indices apply only to the replay. The original 23,810-cell solve remains the only usable result for the corrected design.

The worst pump cells at 3.750 and 3.675 mm were 13996 at (−6.004, 7.597, 8.571) and 15860 at (−7.519, −9.027, −6.974) mm. Both span the inlet annulus between radii 10 and 16 mm near the casing step. At 3.975 mm cell 101 at (5.533, −0.344, 55.226) mm has three corners along the 8 mm outlet bore and the fourth at the outer wall. The corner tetrahedra already score 0.1716, 0.1504 and 0.1739 respectively. Their curved midside nodes multiply those scores by 0.972, 0.915 and 0.991. The flat corner arrangement alone fails the limit in all three cases.

One [normal draft edit](pump/local-review/0.json) rounded the inlet shoulder by 2.5 mm with the [corrected load case](pump/local-review/draft.json). The retry at 4.8 mm and 14 edges per turn produced 30,882 cells. Its worst cell moved to (−17.749, 13.144, 6.056) mm on the inlet sleeve and scored 0.15719. The draft stopped before solving.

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

Iteration 12 met every requirement on its mesh, but the same shape failed on a finer one. The stress at the end of the rib rose by 17%, and the sag by 0.5%. After that, a shape had to hold on two meshes. Iteration 18 did not. Iteration 17 was proposed under the earlier rule. It lacks the required local refinement.

The slope in iteration 15 was a wrong idea. The end of the rib took the load closer to the hole, and the stress rose. In iteration 16 a thicker arm spreads the load, and the highest stress lies in the smooth rounding at the plate. The end of the rib still has a sharp inner edge under the arm. An engineer should look at it before the part is made.

Iterations 0 and 1 failed on a feature name with a hyphen, 3 and 6 on distorted cells, 4 on the solver input, and 7 on memory. Iterations 13 and 19 were checks on finer meshes that ran out of memory.

### The qualified bracket

The draft `qualified` starts from the shape of iteration 17. On a mesh that is finer where the results are decided, the highest stress of that shape rose from 85.8 MPa at the plate to 111.2 MPa at the sharp end of the rib. 92 MPa are allowed. So iteration 17 was not a safe design, and the check was right to refuse it. The agent changed four things:

- The inner edges between the rib and the arm have a rounding of 3 mm.
- The arm is 8 mm thick instead of 6 mm, and the rib 4 mm instead of 3.5 mm.
- The rib ends 2 mm earlier.
- The windows in the plate start lower, because the rounding under the thicker arm ran into them.

| Quantity | Result | Allowed | Size ratio of the two meshes | Change | Estimated remaining error |
| --- | ---: | ---: | ---: | ---: | ---: |
| Stress | 85.3 MPa | 92 MPa | 2.79 | 4.68% | 2.61% |
| Sag | 0.206 mm | 0.3 mm | 1.41 | 0.66% | 1.63% |
| Mass | 90.7 g | 200 g | | 0% | 0% |

The finer mesh has 26,139 cells, and every cell meets the 0.2 limit. A repeated run with the program of commit abc4878a also passes: 30,861 cells, 85.2 MPa, size ratios of 1.52 and 2.66, and 2.7% estimated remaining error. The margin of the stress is 7.2%, which is more than the estimated remaining error. The bracket is 9.6 g heavier than iteration 17.

![Shape of the qualified bracket and its stress](pictures/bracket-qualified.png)

### The first draft

![First shape and its stress](pictures/bracket-5.png)

![Shape of iteration 17 and its stress](pictures/bracket-17.png)

## Enclosure

An assembly of a base, a lid, a fan and a board, joined by mates. **Rejected p-0001** from iteration 9. Its requested finer solve with 30,906 cells ran out of memory. Iteration 8 has the same part and 18,553 cells. The values below are single-mesh results.

| Quantity | Result | Allowed |
| --- | ---: | ---: |
| Stress | 3.1 MPa | 22.5 MPa |
| Movement of the lid | 0.71 mm | 1.5 mm |
| Mass | 204 g | 300 g |

- The first design had walls of 2 mm and 138 g. No mesh for it fitted into the memory, so the walls became 3 mm. The mass comes from the limit of the computer, not from the load.
- The fan opening became 30 mm instead of 36 mm, and feet and posts became square, because the thin round places had no good mesh.
- The screw holes of the board are left out of the solved shape.

![Stress of the enclosure](pictures/enclosure-8.png)

### Finer meshes of the enclosure

The first shape now has a second mesh that the solver accepts. The two meshes have 12,366 and 24,655 cells.

| Quantity | Result | Size ratio | Change | Estimated remaining error |
| --- | ---: | ---: | ---: | ---: |
| Stress | 3.59 MPa | 1.84 | 20.2% | 24.0% |
| Movement of the lid | 0.717 mm | 1.58 | 2.5% | 4.3% |

The movement meets the 5% limit and the stress does not. Its highest value lies 0.5 mm below the sharp inner corner where the lid is glued on the end wall. A finer mesh will not settle it.

The agent tried to remove that corner in the draft:

1. A rounding of 3 or 4 mm all around the lid needs too many small cells. At 10 mm and 8 edges per turn, 605 of 16,027 cells were too flat.
2. A lid with a rounding of 12 mm along its long edges, glued on the straight side walls, gives a good mesh of about 12,000 cells. The movement falls to 0.48 mm. The highest stress moved to the sharp foot of the slot beside the end wall, 4.2 MPa. The finer mesh had 23,462 cells, and the memory allowed 23,301.
3. A deeper slot with a round bottom gives 3.8 MPa, 2 mm from the inner corner between the end wall and the side wall. The round bottom runs into that corner with an angle of zero, and one cell there reached only 0.083 on the finer mesh.
4. Rounding that corner as well made the rounding run into the fan, so the shape was refused.
5. End walls that stand only on the flat floor remove that corner. Each has a rounded foot of 4 mm and an open gap to the side walls. Two versions failed before the solve: one rounding did not fit, and one mesh had flat cells at the rounded top corners of the end walls. With square top corners, the highest stress moved to the sharp corner of a square foot of the enclosure, 6.6 MPa on 28,744 cells.
6. Round feet with a root rounding of 2 mm remove the last sharp corner that decided the result. The highest stress is 5.3 MPa on this rounding, and the movement is 0.643 mm. The first mesh already had 21,073 cells, and the memory allowed 21,658, so there was no room for a second mesh.
7. The same shape with larger cells gave no result within the 600 seconds that the project allows for one change.

So the last shape has one mesh and no measured error. Its stress is 24% of the 22.5 MPa allowed, its movement 43% of 1.5 mm, and its mass 208 g of 300 g. These values are not proof until a second mesh confirms them.

![Stress of the enclosure with the channel lid](pictures/enclosure-channel.png)

![Stress of the last enclosure shape with open ends](pictures/enclosure-open-ends.png)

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
- Three more settings gave no usable second result with the program of that time.

![Stress of the pump](pictures/pump.png)

### Finer meshes of the pump

Every pump shape below was solved on two meshes with a measured size ratio. The columns with a percent sign are the estimated remaining errors, and 5% is allowed.

| Shape | Cells of the finer mesh | Ratio, movement | Ratio, stress | Movement | Stress |
| --- | ---: | ---: | ---: | ---: | ---: |
| Iteration 11, first mesh 7.5 mm | 22,223 | 1.47 | 1.83 | 5.8% | 8.4% |
| Iteration 11, first mesh 6.5 mm | 24,753 | 1.46 | 1.93 | 6.1% | 14.1% |
| Casing 7 mm, cover 5 mm, hub 38 mm, rounding 12 mm | 23,665 | 1.47 | 1.81 | 5.4% | 6.1% |
| Casing 7 mm, cover 6 mm, hub 46 mm, rounding 13 mm | 29,064 | 1.24 | 2.53 | 4.4% | 8.4% |
| Casing 7 mm, cover 6 mm, hub 50 mm, rounding 10 mm | 24,130 | 1.49 | 2.50 | 6.9% | 5.3% |

- The last shape gives 16.0 MPa of 82.5 MPa allowed, 0.035 mm of 0.1 mm and 931 g of 1,600 g. No shape passes both checks.
- The movement itself changes little, from 1% to 3.4% between two meshes. The estimate assumes the slowest order of one, so it needs a larger ratio or a smaller change.
- The first mesh cannot be much coarser than 9,500 cells, and the memory allows 18,000 to 32,000, depending on what else runs on the computer. The run with 32,000 could adapt its first mesh before the check. It passed the movement but had too little left for a ratio of 1.3.
- In the shape with a hub of 46 mm the highest stress moved to the shaft beside the sharp end of the hub, where it keeps growing.

A computer with more memory for one solve is the most direct next step.

![Stress of the last pump shape](pictures/pump-finer.png)
