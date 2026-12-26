# python3 spleeter-to-parts.py out.bin, beside spleeter's 4stems model unpacked in sp/ (github.com/deezer/spleeter/releases, v1.4.0), needs tensorflow and numpy
# the voice net, the first of the four in spleeter's 4stems checkpoint -> one flat file: 6 convs, 6 deconvs, 1 last conv
# a weight is its number times that number's size times its scale, which keeps the small ones exact
# conv: scales f32[out], bias f32[out] (its batch norm folded in), i8[k][k][in][out]
# deconv: scales f32[out], bias f32[out], then after-gain f32[out], after-add f32[out], i8[in][k][k][out]
import os,sys; os.environ['TF_CPP_MIN_LOG_LEVEL']='3'
import numpy as np, tensorflow as tf
r=tf.train.load_checkpoint('sp/model'); g=r.get_tensor
nm=lambda b,i: b if i==0 else f'{b}_{i}'
out=open(sys.argv[1],'wb'); w8=lambda a:out.write(a.astype(np.int8).tobytes()); wf=lambda a:out.write(a.astype('<f4').tobytes())
def bn(i):
    n=nm('batch_normalization',i); a=g(n+'/gamma')/np.sqrt(g(n+'/moving_variance')+1e-3); return a,g(n+'/beta')-g(n+'/moving_mean')*a
def quant(k):  # last axis is out
    s=np.abs(k).reshape(-1,k.shape[-1]).max(0)/127**2; s[s==0]=1; return s,np.sign(k)*np.round(np.sqrt(np.abs(k)/s))
for net in range(1):
    for l in range(6):
        k,b=g(nm('conv2d',net*7+l)+'/kernel'),g(nm('conv2d',net*7+l)+'/bias'); a,c=bn(net*12+l)
        s,q=quant(k*a); wf(s); wf(b*a+c); w8(q)
    for l in range(6):
        k,b=g(nm('conv2d_transpose',net*6+l)+'/kernel'),g(nm('conv2d_transpose',net*6+l)+'/bias'); a,c=bn(net*12+6+l)
        k=k.transpose(3,0,1,2); s,q=quant(k); wf(s); wf(b); wf(a); wf(c); w8(q)
    k,b=g(nm('conv2d',net*7+6)+'/kernel'),g(nm('conv2d',net*7+6)+'/bias'); s,q=quant(k); wf(s); wf(b); w8(q)
