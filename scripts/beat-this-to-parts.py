# packs beat this! final0 (https://github.com/CPJKU/beat_this, as onnx/beat_this.onnx in https://github.com/mosynthkey/beat_this_cpp)
# into the order native/src/dj/count.rs reads it: 8-bit tables with a scale for each output, everything small as it is
# usage: beat-this-to-parts.py beat_this.onnx native/assets/models/beats.bin
import sys
import onnx,numpy as np,struct
from onnx import numpy_helper as nh
m=onnx.load(sys.argv[1]); W={i.name:nh.to_array(i).astype(np.float32) for i in m.graph.initializer if nh.to_array(i).dtype.kind=='f'}
mats=iter([W[k] for k in W if 'MatMul' in k]); conv=[W[k] for k in W if 'Conv' in k]
out=bytearray(); 
def raw(a): out.extend(np.asarray(a,np.float32).tobytes())
def table(w):  # inputs by outputs
    w=np.ascontiguousarray(w); s=np.abs(w).max(0)/127; s[s==0]=1; raw(s); out.extend(np.clip(np.round(w/s),-127,127).astype(np.int8).tobytes())
bn='frontend.stem.bn1d.'; std=np.sqrt(W[bn+'running_var']+1e-5); raw(W[bn+'weight']/std); raw(W[bn+'bias']-W[bn+'weight']*W[bn+'running_mean']/std)
# a convolution as a table from its window, moment by moment, band by band, channel by channel, to its outputs
def con(w,b): table(w.transpose(3,2,1,0).reshape(-1,w.shape[0])); raw(b)
con(conv[0],conv[1])
def block(p,at,ff):
    raw(W[p+at+'.norm.gamma']); q=next(mats); g=next(mats); o=next(mats); table(q); table(g); raw(W[p+at+'.to_gates.bias']); table(o)
    raw(W[p+ff+'.net.0.gamma']); a=next(mats); b=next(mats); table(a); raw(W[p+ff+'.net.1.bias']); table(b); raw(W[p+ff+'.net.4.bias'])
    print(p,at,q.shape,g.shape,o.shape,a.shape,b.shape)
for i in range(3):
    p=f'frontend.blocks.{i}.partial.'; block(p,'attnF','ffF'); block(p,'attnT','ffT'); con(conv[2+2*i],conv[3+2*i])
table(next(mats)); raw(W['frontend.linear.bias'])
for i in range(6): block(f'transformer_blocks.layers.{i}.','0','1')
raw(W['transformer_blocks.norm.gamma']); h=next(mats); raw(h); raw(W['task_heads.beat_downbeat_lin.bias']); assert next(mats,None) is None
open(sys.argv[2],'wb').write(out); print(len(out)/1e6,'MB')
