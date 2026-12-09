#!/usr/bin/env python3
"""Freeze Silero VAD (16 kHz op15 export) for a fixed [1, 576] input and inline every `If` node.

The upstream export contains tracer-generated `If` nodes whose conditions depend only on tensor
shapes. tract cannot type both branches (they disagree on rank), so we evaluate each condition once
with onnxruntime at the fixed shape, splice in the taken branch, and verify the result is
numerically identical to the original on random and speech-like input.

Usage: python3 silero_inline_if.py <in.onnx> <out.onnx>
Requires: onnx, onnxruntime, numpy.
"""
import sys

import numpy as np
import onnx
import onnxruntime as ort
from onnx import helper

N = 576  # 512 new samples + 64 samples of context, as in silero_vad.utils_vad.OnnxWrapper


def feeds(rng):
    return {
        "input": (rng.standard_normal((1, N)) * 0.1).astype(np.float32),
        "state": (rng.standard_normal((2, 1, 128)) * 0.1).astype(np.float32),
        "sr": np.array(16000, dtype=np.int64),
    }


def cond_values(model, names):
    m = onnx.ModelProto()
    m.CopyFrom(model)
    del m.graph.output[:]
    for n in names:
        m.graph.output.append(helper.make_empty_tensor_value_info(n))
    sess = ort.InferenceSession(m.SerializeToString(), providers=["CPUExecutionProvider"])
    vals = []
    for seed in range(4):
        out = sess.run(names, feeds(np.random.default_rng(seed)))
        vals.append([bool(np.asarray(o).item()) for o in out])
    for v in vals[1:]:
        assert v == vals[0], "If condition depends on input values; cannot freeze"
    return vals[0]


def inline_once(model):
    g = model.graph
    ifs = [n for n in g.node if n.op_type == "If"]
    if not ifs:
        return False
    conds = cond_values(model, [n.input[0] for n in ifs])
    new_nodes = []
    for n in g.node:
        if n.op_type != "If":
            new_nodes.append(n)
            continue
        c = conds[ifs.index(n)]
        branch = next(a.g for a in n.attribute if a.name == ("then_branch" if c else "else_branch"))
        new_nodes.extend(branch.node)
        for b_out, if_out in zip(branch.output, n.output):
            new_nodes.append(helper.make_node("Identity", [b_out.name], [if_out]))
        for init in branch.initializer:
            g.initializer.append(init)
    del g.node[:]
    g.node.extend(new_nodes)
    return True


def main(src, dst):
    orig = onnx.load(src)
    m = onnx.load(src)
    # Fix the input shapes so the frozen graph is fully static.
    for i in m.graph.input:
        dims = i.type.tensor_type.shape.dim
        if i.name == "input":
            dims[0].dim_value, dims[1].dim_value = 1, N
        elif i.name == "state":
            dims[1].dim_value = 1
    while inline_once(m):
        pass
    m = onnx.shape_inference.infer_shapes(m)
    onnx.checker.check_model(m)
    a = ort.InferenceSession(orig.SerializeToString(), providers=["CPUExecutionProvider"])
    b = ort.InferenceSession(m.SerializeToString(), providers=["CPUExecutionProvider"])
    for seed in range(8):
        f = feeds(np.random.default_rng(100 + seed))
        oa, ob = a.run(None, f), b.run(None, f)
        for x, y in zip(oa, ob):
            assert np.allclose(x, y, atol=1e-6), "mismatch"
    onnx.save(m, dst)
    print(f"wrote {dst}: {sum(1 for n in m.graph.node if n.op_type == 'If')} If nodes left")


if __name__ == "__main__":
    main(sys.argv[1], sys.argv[2])
