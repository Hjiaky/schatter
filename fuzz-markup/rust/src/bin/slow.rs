//! Times the parser on the shapes most likely to cost it more than linear
//! time, at the sizes a server may send (4000 characters) and the most the
//! native client reads (10 000).
use std::time::Instant;

fn main() {
    let id = "a".repeat(64);
    let shapes: Vec<(&str, Box<dyn Fn(usize) -> String>)> = vec![
        ("*", Box::new(|n| "*".repeat(n))),
        ("*a ", Box::new(|n| "*a ".repeat(n / 3))),
        ("**a ", Box::new(|n| "**a ".repeat(n / 4))),
        ("||a ", Box::new(|n| "||a ".repeat(n / 4))),
        ("*a", Box::new(|n| "*a".repeat(n / 2))),
        ("**a", Box::new(|n| "**a".repeat(n / 3))),
        ("*x then a*", Box::new(|n| "*x".repeat(n / 2 - 1) + "a*")),
        ("nest 8 then open", Box::new(|n| "*a".repeat(8) + &"*a ".repeat(n / 3 - 8))),
        ("`", Box::new(|n| "`".repeat(n))),
        ("` a", Box::new(|n| "` a".repeat(n / 3))),
        ("[", Box::new(|n| "[".repeat(n))),
        ("_", Box::new(|n| "_".repeat(n))),
        ("h", Box::new(|n| "h".repeat(n))),
        ("http://", Box::new(|n| "http://".repeat(n / 7))),
        ("https://a*", Box::new(|n| "https://a*".repeat(n / 10))),
        ("x https://.", Box::new(|n| "x https://".to_owned() + &".".repeat(n - 10))),
        ("<@", Box::new(|n| "<@".repeat(n / 2))),
        ("<@ + 63 hex", Box::new(|n| ("<@".to_owned() + &"a".repeat(63)).repeat(n / 65))),
        ("mentions", Box::new(move |n| format!("<@{id}>").repeat(n / 67))),
        ("```\\n", Box::new(|n| "```\n".repeat(n / 4))),
        ("```x\\n", Box::new(|n| "```x\n".repeat(n / 5))),
        ("> \\n", Box::new(|n| "> a\nb\n".repeat(n / 6))),
        ("ü*", Box::new(|n| "ü*".repeat(n / 2))),
        ("😀**", Box::new(|n| "😀**".repeat(n / 3))),
        ("nested ** || *", Box::new(|n| "**a ||b *c ".repeat(n / 11))),
        ("*a* nested", Box::new(|n| { let k = n / 4; "*a".repeat(k) + &"a*".repeat(k) })),
        ("**( *( ||(", Box::new(|n| { let k = n / 6; "**a*a||a".repeat(k / 2) + &"a||a*a**".repeat(k / 2) })),
    ];
    println!("{:<20} {:>9} {:>9} {:>9}", "shape", "1000 ch", "4000 ch", "10000 ch");
    for (name, make) in &shapes {
        let mut row = format!("{name:<20}");
        for n in [1000, 4000, 10_000] {
            let s = make(n);
            let started = Instant::now();
            let mut reps = 0;
            while started.elapsed().as_millis() < 200 || reps < 3 {
                let _ = markup_fuzz::markup::parse(&s);
                reps += 1;
            }
            let us = started.elapsed().as_micros() as f64 / reps as f64;
            row += &format!(" {:>7.0}us", us);
        }
        println!("{row}");
    }
}
