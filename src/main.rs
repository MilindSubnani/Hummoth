#![allow(dead_code)]
mod dj { #[path="../../a/b/dj/scnet.rs"] pub mod scnet; #[path="../../a/b/dj/split.rs"] pub mod split; }
mod old { #[path="../../old/x/dj/split.rs"] pub mod split; }
fn main(){
 let r=48_000; let tau=std::f32::consts::TAU; let mut n=1u32;
 let s:Vec<f32>=(0..r*20).flat_map(|i|{let t=i as f32/r as f32;let b=t%0.5; n=n.wrapping_mul(1664525).wrapping_add(1013904223); let z=(n>>16) as f32/65536.-0.5;
  let v=(1..9).map(|k|(tau*65.4*k as f32*t).sin()/k as f32).sum::<f32>()*0.1+(tau*50.*b).sin()*(-b*12.).exp()*0.4+z*0.2*(-((t%0.25)*60.)).exp()+0.05*(tau*440.*t+3.*(tau*5.*t).sin()).sin(); [v,v*0.9]}).collect();
 for _ in 0..3 {
  let t=std::time::Instant::now(); let p=dj::split::split(&s,48000,||true).unwrap(); let new=t.elapsed().as_secs_f32()/20.;
  let t=std::time::Instant::now(); old::split::split(&s,48000,||true).unwrap(); let was=t.elapsed().as_secs_f32()/20.;
  let e:Vec<f32>=p.iter().map(|v|v.iter().map(|v|v*v).sum::<f32>()).collect();
  println!("{} threads of {:?}: new {new:.3} old {was:.3} s/s, parts {e:?}", dj::split::hands(), std::thread::available_parallelism()); }
}
