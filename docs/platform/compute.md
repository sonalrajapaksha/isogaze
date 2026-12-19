# Remote, live and distributed compute

[Master §8](../../ParaView-Alternative-Master-Spec.md) · HPC-01, HPC-02, LIVE-01, OPS-01

## P1 remote worker and live data

Launch a Linux worker via authenticated SSH or connect to a secured existing service. Negotiate protocol and capabilities, enforce session ownership and approved source roots, and cap request/data volumes separately. Use established authenticated transport. Keep data near compute and send metadata, LOD, tiles or extracts as requested. Local geometry mode handles camera input independently of RPC. Make image streaming a documented mode with latency and bandwidth tradeoffs.

A session exposes authenticated identity, stable ID, sequence and request IDs, heartbeat, expiry and checkpoint. On disconnect preserve local state and show stale status. Reconnect with bounded backoff and reattach to the same authorized session. Replay safely and reconcile events from the last acknowledged sequence. If expired, present recovery from checkpoint with clearly identified new execution. Only an authorized owner can attach, read, cancel or fetch outputs. Verify duplicate handling, version negotiation, expiry, WAN camera responsiveness and upgrade/rollback.

Local or remote watchers ingest completed files or confirmed stable writes, tag incomplete inputs, bound subscriptions and apply an explicit producer/consumer backpressure policy. Keep dropped display previews distinct from unavailable scientific samples.

## P2 cluster and in-situ

Submit versioned execution plans through Slurm/PBS adapters with explicit rank/CPU/GPU/wall-time quotas. Declare partition mapping, ownership, halos, global reductions and local/global phases by operator. Validate partition interface and serial reference equality before adding load balancing or compositing. For rank failure or cancel, ensure collectives and scheduler reach terminal state and use checkpoint/restart when available. Document support at tested rank sizes and cluster setups using B13.

Integrate with Catalyst/Conduit-compatible APIs or a documented adapter. Negotiate C ABI and frame schemas. Declare ownership/lifetime of buffers, transfer/copy, synchronous/asynchronous behavior, allowed overhead, time limits and drop/block policy. Support controlled trigger extracts, frame replay and representative C/C++/Fortran/Python integration examples. Validate bounded simulation overhead and scientific coverage independently.
