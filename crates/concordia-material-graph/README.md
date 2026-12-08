# concordia-material-graph

Per-pixel shader graphs for Concordia materials (ADR-0386): noise, textures, UV tricks, maths and view effects wired into a material's colour, finish, normals, emission and blend masks.

A graph lives in the material's `.material.ron` as `shader: (nodes: {...}, drives: {...})`. This crate checks it, compiles it into a program whose numbers are data (so changing a value never recompiles a shader), runs it on the CPU as the reference, and lists its nodes for the editor and agents (`material.list_nodes`).
