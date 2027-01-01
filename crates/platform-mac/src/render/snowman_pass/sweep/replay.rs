use super::*;

const STRIP: Rect = Rect::new(420., 897., 672., 85.);

fn start(stage: &mut Stage, depth: u32, fps: u32) -> Desk {
    stage.snow = Snow::new(1512., 982., DENSITIES[0].1, fps as f32);
    stage.snow.set_wind(WINDS[3].1);
    crate::dock::set_snow_dock(&mut stage.snow, Some(STRIP));
    stage.snow.step(&[], &[]);
    stage.paint(&[], &[seed(stage, 0, depth*256), seed(stage, DOCK, depth*256)]);
    Desk::new(1512., 982., &[])
}

fn ease(t: f64) -> f64 {
    let u = t.clamp(0., 1.);
    u*u*(3.-2.*u)
}

fn play(stage: &mut Stage, desk: &mut Desk, time: f64, at: [f64;2]) -> Vec<u8> {
    let delta = stage.scene.try_scooped().unwrap();
    stage.snow.set_pointer(time, at);
    stage.snow.step_objects(desk,ObjectLayer::Front, &[],time,Some(delta));
    stage.paint(&[], &[])
}

#[test]
#[ignore = "replay pointer paths on Metal, one line per gesture"]
fn gestures() {
    let mut stage = Stage::new(1);
    for fps in [30,60] {
        for depth in [2,4,8,20] {
            for dock in [false,true] {
                let (x,base) = if dock {(620., STRIP.y)} else {(150.,982.)};
                for kind in ["sweep","slow","flick","rub","dock","icons","window","park","skim"] {
                    if matches!(kind,"dock"|"icons") && !dock || matches!(kind,"window"|"park") && dock { continue; }
                    for j in 1..=3 {
                        for w in [2.,4.,6.] {
                            let mut desk = start(&mut stage,depth,fps);
                            let v = f64::from(j);
                            let (length,seconds) = match kind {
                                "slow" => (125.+v*20.,1.7),
                                "flick" => (162.,243./(1000.*v)),
                                "rub" => (50.+5.*v,0.85),
                                "sweep" => (45.+v*15.,0.36),
                                _ => (0.,0.38),
                            };
                            let mut first = None;
                            let mut last = [x,base];
                            let mut travel = 0.;
                            let mut missed = None;
                            let mut far = x;
                            let mut pending = false;
                            let mut distance = 0.;
                            let mut contacts = 0;
                            let mut peak = 0;
                            for frame in 0..=(seconds*fps as f64).ceil() as u32 + fps/5 + 3 {
                                let t = f64::from(frame)/f64::from(fps);
                                let u = (t/seconds).min(1.);
                                let a = ease(u);
                                let jitter = w*(u*10.+v).sin();
                                let y = base - (0.5*f64::from(depth)).min(6.);
                                let back = 12.*ease((t-seconds)/0.12);
                                let at = match kind {
                                    "dock" => [725.+(400.*v-800.)*(1.-a),930.-(170.+w*24.)*(1.-a)+jitter],
                                    "icons" => [490.+470.*a,907.+v*8.+jitter],
                                    "park" => [2.+(130.+v*97.)*(1.-a),981.-(120.+w*42.)*(1.-a)],
                                    "window" => [332.-(45.+v*100.)*(1.-a),979.-(100.+w*21.)*(1.-a)],
                                    "skim" => [x+200.*a,base-2.-(18.+v*w)*(1.-a)],
                                    "rub" => [x+length*(ease(3.*u)-1.7*ease(3.*u-1.)+2.*ease(3.*u-2.)),y+jitter],
                                    _ => [x+length*a-back,y+jitter],
                                };
                                let at = [at[0],at[1].min(if dock && !matches!(kind,"dock"|"icons") {base-0.5} else {981.5})];
                                let dx = at[0]-last[0];
                                let dy = at[1]-last[1];
                                if frame>0 { travel += dx.abs(); }
                                let delta = stage.scene.try_scooped().unwrap();
                                if pending {
                                    if delta==0 { missed.get_or_insert("contact"); }
                                    else {contacts+=1;}
                                }
                                stage.snow.set_pointer(t,at);
                                stage.snow.step_objects(&mut desk,ObjectLayer::Front,&[],t,Some(delta));
                                stage.paint(&[], &[]);
                                let p = stage.snow.params();
                                pending = p.gather_slot < effects_render::SLOTS as u32 && p.return_units==0;
                                if frame>0 && dx.abs()>dy.abs() && dx.hypot(dy)*f64::from(fps)>900. && !pending && desk.count()==0 {
                                    missed.get_or_insert("speed");
                                }
                                far = far.max(at[0]);
                                if far-at[0]>10. && p.return_units>0 { missed.get_or_insert("reverse"); }
                                if pending { distance+=dx.abs(); }
                                if desk.count()>0 {first.get_or_insert((frame,travel));}
                                peak = peak.max(desk.count());
                                last = at;
                            }
                            let (at, travel) = first.unwrap_or_default();
                            let gate = if at>0 {"ok"} else {missed.unwrap_or(if distance<60. {"distance"} else if seconds<0.3 {"time"} else {"mass"})};
                            println!("path {kind} {depth} {fps} {dock} {j} {w} {gate} {at} {travel:.1} {contacts} {peak}");
                        }
                    }
                }
            }
        }
    }
}

#[test]
#[ignore = "stream Retina frames to the movie encoder"]
fn movie() {
    let depth = std::env::var("DEPTH").unwrap().parse().unwrap();
    let mut file = std::fs::File::create(std::env::var_os("MISTLE_SNOWMAN_FRAMES").unwrap()).unwrap();
    for (part,frames) in [(0,108),(1,174),(2,198)] {
        let mut stage = Stage::new(1);
        stage.target = Target::new(&stage.queue.device(),CGSize::new(3024.,1964.),2.);
        let mut desk = start(&mut stage,depth,60);
        for frame in 0..frames {
            let t = f64::from(frame)/60.;
            let f = f64::from(frame)-28.;
            let x = match part {
                0 => 91.+192.*ease(f/9.)-12.*ease((f-9.)/7.),
                1 => 115.+85.*ease(f/22.)-131.*ease((f-22.)/26.)+185.*ease((f-48.)/33.)-91.*ease((f-81.)/23.),
                _ => 463.+575.*ease(f/121.),
            };
            let base = if part==2 {STRIP.y} else {982.};
            let wobble = (0.26*f.clamp(0.,[16.,104.,121.][part])).sin();
            let y = base - (f64::from(depth)*0.5+3.*wobble).max(0.75) - 46.*(1.-ease((f+20.)/16.)+ease((f-[24.,113.,130.][part])/16.));
            let mut pixels = play(&mut stage,&mut desk,t,[x,y]);
            for row in ((2.*y) as usize-12)..((2.*y) as usize+13).min(1964) {
                for col in ((2.*x) as usize-12)..((2.*x) as usize+13) {
                    let d = (col as f64-2.*x).hypot(row as f64-2.*y);
                    if (6.0..=11.).contains(&d) {
                        let i = 4*(row*3024+col);
                        let c = if (7.5..9.5).contains(&d) {255} else {18};
                        pixels[i..i+4].copy_from_slice(&[c,c,c,255]);
                    }
                }
            }
            eprintln!("mark {part} {frame} {x:.2} {y:.2} {} {:?}",desk.count(),stage.snow.params().balls[0]);
            file.write_all(&pixels).unwrap();
        }
    }
}
