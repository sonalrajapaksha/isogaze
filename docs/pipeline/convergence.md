# When a nonlinear solve stops

[Assemblies](assemblies.md) · [Case model](case-model.md) · [Connectors](connectors.md)

A nonlinear step needs a balance of forces at each part of the load. Sometimes the solver finds none and stops. Isogaze then says where and why, and it tries safe repairs on its own. This works for every CalculiX case of version 3 with a nonlinear step, not only for contact.

## What the message says

- How much of the load the solver reached, and in which solver step. With bolts, solver step 1 is the tightening.
- The place and direction of the largest force without balance.
- The contact that opens and closes there, with the smallest and the largest number of contact points in the last 12 tries.
- The element that is about to fold, if the shape of one fell below a tenth of its first quality.
- That a part moves away without limit, if the last tries moved it by more than ten times the size of the model. No repair helps then. Something must hold the part.
- When the time limit ends the run: whether the solver still made progress, so that more time helps, or whether it tried the same part of the load 24 times or more, so that more time does not help. Isogaze does not start a repair then, because no time is left.

The solver does not say which contact changes. Isogaze takes the one whose surfaces are closest to the largest forces of the last tries. With several contacts close together, this can name a neighbour.

## The repairs and their order

| Order | Repair | Who starts it | What changes |
| ---: | --- | --- | --- |
| 1 | A smaller first step | Isogaze | The first part of the load is ten times smaller, and the solver may use more and smaller parts. The model and the full load stay the same |
| 2 | Contact settled before the load | Isogaze, if the case has contact | In the first step, 1% of the load acts first and closes the contacts. The rest follows. The full load stays the same |
| 3 | A better mesh at that place | Isogaze in `isogaze run`. You or the agent in `isogaze solve` | The elements at the place of the stop get half their size, through `refined_places` in the [mesh request](sizes-and-refinement.md). The shape and the loads stay the same |
| 4 | A start with inertia | An engineer approves it | The case gets `dynamic_start_s`. This changes the physics on the way to the result |

Repairs 1 and 2 build on each other. Repair 3 starts again from the original load steps on the new mesh. All tries share the wall time of the solve. The result lists each repair with its reason and the message of the stop before it, under `provenance.repairs`. A result without that list needed none.

Repair 3 does not change your mesh request. Another `isogaze run` of the same project therefore starts with the original mesh and repeats the repair. To avoid that, copy the place into `refined_places`. The repair needs a mesh request that takes `refined_places`, so a swept mesh is not refined, and neither is a run with an accuracy goal.

Isogaze does not repair a run that continues from a checkpoint. It also does not repair a case with an amplitude of its own by settling the contact.

## Start with inertia

A thin arch or a snap can jump from one shape to another. No static path leads there. With `"dynamic_start_s": 0.05` in a static step with large displacement, the solver first applies the load over 0.05 s with inertia and strong damping. Then it holds the full load in a static step until the forces balance. Every material needs a density.

The time should be several times longer than the slowest vibration of the part. If the part has more than one stable shape under the full load, the path decides which one it takes. For this reason the setting is a part of the case. When an agent proposes it, an engineer approves the change as any other change of the case.

## What was tried

A clamped steel arch with a radius of 0.5 m and a thickness of 2 mm was pressed from outside.

| Arch | Static step | With a start of 0.05 s with inertia |
| --- | --- | --- |
| 20 degrees, 1.5 MPa | Finds the way through the snap. The crown moves by 14.3435 mm | Ends in the same shape, 14.3435 mm |
| 40 degrees, 1 MPa | Stops at 27 % to 69 % of the load, depending on the mesh. A smaller first step does not help | Reaches the full load |
| 70 degrees, 0.4 MPa | Stops at 60 % | Not tried |
| 100 degrees, 0.2 MPa | Stops at 85 % | Not tried |

The stop of the 40 degree arch is a seeded mistake of `large-displacement`. The capability check fails if the program does not stop there with an explanation.

### A smaller first step

The bent titanium strip `cantilever-elastica-titanium-alpha4` got load steps that are too coarse: `first` 0.5, `smallest` 0.4 and `largest` 0.5. The solver stopped at 50% of the load. Isogaze made the first step smaller by itself and reached the full load. The tip moved by 0.40142 m and -0.19691 m. The exact values are 0.401979 m and -0.197365 m. The whole run with the repair took 22 s.

### A setting that swings

A press fit of a shaft in a ring did not converge, because the contact stuck too stiffly to its partner. The solver tried the second part of the load more than 60 times and reached the time limit after 300 s. A repair starts only after the solver gives up, so none started. Two things changed. The contact now sticks more softly, and the same press fit takes 10 tries for each part of the load. The message at the time limit now tells such swinging from slow progress.

### A time limit that is too short

The beam `cantilever-opposing-dead-loads` needs about 100 s. With `--wall-time 20` the message said that the solver reached its limit at 24% of the load, while it still made progress, and that a longer limit helps.

### A better mesh at the place of the stop

A titanium beam, 1 m long and 40 mm square, was pressed along its axis with a very large force. The force is given here as a share of the axial stiffness. Such a load is far beyond a real design, and it makes elements fold.

| Largest element | Load | Result |
| ---: | ---: | --- |
| 0.1 m | 5% to 10%, 15% | Solved without a repair |
| 0.1 m | 12% | Stopped at 2.5% of the load. The smaller first step solved it |
| 0.1 m | 30%, 100% | Stopped at 37% and 15% of the load, also after the better mesh |
| 0.2 m or more | 8%, 10%, 13% | Solved without a repair |
| 0.2 m or more | 12%, 15% | Stopped at 99% and 6% of the load, also after the better mesh |

So the better mesh ran by itself on four real stops, in the right order, but it solved none of them. At 15% a mesh with 0.1 m elements everywhere solved, and the finer place alone did not. Bending of the same beam, with only a few elements along its length, never stopped. The program rejects the results that solved here, because the elements are too distorted or too coarse.

### What is not proven

- The better mesh has not yet solved a real stop.
- The repair "contact settled before the load" has unit tests, but no real solve has reached it. Five stored contact cases ran eight times with large displacement, load steps of up to half the load, and 1 to 300 times their load. All eight runs reached the full load without a repair. The three most extreme ones failed the check for small strain.
- None of the assemblies that solved in the [set of 50](assembly-set.md) used a repair.
