# Product model

[Capability registry](capabilities.md) · [Evidence rules](../product/full-platform/evidence.md) · [Durable projects](../projects/persistence.md) · [Agent interface](../agent/interface.md)

A project records what the product must do, what was assumed, and which requirements are met by which result. The entries are in the `product_model` part of the project file.

## Entries

| Entry | Content |
| --- | --- |
| Requirement | Quantity, unit, limit, load case, safety factor and source |
| Assumption | Statement, reason and effect |
| Claim | The requirement that is met, the value, the margin and the evidence |

Every entry has an id, such as `requirement-1`, the name of the proposer and the time. It is `proposed` until an engineer confirms it. An engineer can withdraw an entry with a reason. Entries are never deleted or edited. To change a requirement, withdraw it and propose a new one.

`quantity` names a number in the `evidence` part of the solve result, as in a [reference case](capabilities.md#reference-case). An output of a version 3 case is written as `outputs/<name>/value`. You choose the name in the case, and the claim is judged by the declared type of the output. If the result has no such name, the refusal lists the names it has. The unit must be the unit of the reference cases, because no units are converted.

## Propose an entry

Write the draft as JSON. A draft holds one of `requirement`, `assumption` and `claim`.

```json
{
  "requirement": {
    "quantity": "tip_displacement_m",
    "unit": "m",
    "limit": {"at_most": 0.003},
    "load_case": "The full load on the free end",
    "safety_factor": 1.5,
    "source": "Customer specification 4.2"
  }
}
```

```json
{"assumption": {"statement": "The root does not move", "reason": "The wall is much stiffer", "effect": "The real deflection is larger if the wall gives way"}}
```

```json
{"claim": {"requirement": "requirement-1"}}
```

```sh
isogaze product propose project.json draft.json
isogaze product show project.json
isogaze product confirm project.json requirement-1 --engineer "A. Engineer"
isogaze product withdraw project.json requirement-1 --engineer "A. Engineer" --reason "Replaced by version 5"
```

A claim names only its requirement. Isogaze reads the value from the stored result, so nobody can type a value or a margin.

`confirm` and `withdraw` need an interactive terminal. They show the entry and ask for a code from its digest. The **Requirements** tab under **Review** in the desktop does the same with a checkbox. Each decision is written to the agent journal first. An agent can read entries with `product_read` and propose them with `product_propose`. No tool confirms or withdraws.

## Margin

| Limit | Allowed value | Margin |
| --- | --- | --- |
| `at_most` | limit / safety factor | (allowed − size of the value) / allowed |
| `at_least` | limit × safety factor | (value − allowed) / allowed |

Limits are above 0, and safety factors are at least 1.

## When a claim is refused

- An engineer has not confirmed the requirement, or has withdrawn it.
- The result is out of date, or Isogaze cannot confirm that it is current.
- The result failed its verification.
- The capability is below level 2 for this result, which includes a result outside the proven range and an engine whose cases have not run again.
- Fewer than five reference cases confirm this type of quantity, or no study of this type shows its order.
- The unit differs from the unit of the reference cases.
- The margin is smaller than the largest error in the passing reference cases.

An engineer can confirm a claim only when no assumption is still open. Confirm or withdraw each one first.

## When a claim is out of date

Isogaze judges every claim again each time it is shown. Nothing is stored about its state. A claim is out of date when any reason above applies now, or when the case, the solved result, the engine, the requirement, the assumptions or the value differ from the claim. The reasons are listed with it. Withdraw the claim and propose a new one from the new result.

## File version

The first entry moves the project file to `schema_version` 3. The old file is kept beside it as `project.json.schema-1.json` or `project.json.schema-2.json`, unchanged. Earlier versions of Isogaze refuse version 3 by name. To go back, copy the kept file over `project.json`. This drops the entries and every later change. A project without entries stays at its version.
