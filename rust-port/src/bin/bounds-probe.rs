use std::{env, process::ExitCode};

use castle_rust::bounds::Bounds;
use glam::Vec3;

fn main() -> ExitCode {
    let args: Vec<_> = env::args().skip(1).collect();
    let [command, coordinates @ ..] = args.as_slice() else {
        return usage();
    };
    let values = coordinates
        .iter()
        .map(|value| {
            value
                .parse::<f32>()
                .ok()
                .filter(|number| number.is_finite())
        })
        .collect::<Option<Vec<_>>>();
    let result = match (command.as_str(), values.as_deref()) {
        ("empty", Some([ax, ay, az, bx, by, bz])) => {
            bounds(*ax, *ay, *az, *bx, *by, *bz).is_empty()
        }
        ("contains", Some([ax, ay, az, bx, by, bz, x, y, z])) => {
            bounds(*ax, *ay, *az, *bx, *by, *bz).contains(Vec3::new(*x, *y, *z))
        }
        ("collides", Some([ax, ay, az, bx, by, bz, cx, cy, cz, dx, dy, dz])) => {
            bounds(*ax, *ay, *az, *bx, *by, *bz).collides(bounds(*cx, *cy, *cz, *dx, *dy, *dz))
        }
        _ => return usage(),
    };
    println!("{}", u8::from(result));
    ExitCode::SUCCESS
}

fn bounds(ax: f32, ay: f32, az: f32, bx: f32, by: f32, bz: f32) -> Bounds {
    Bounds {
        min: Vec3::new(ax, ay, az),
        max: Vec3::new(bx, by, bz),
    }
}

fn usage() -> ExitCode {
    eprintln!("use empty, contains, or collides with finite coordinates");
    ExitCode::from(2)
}
