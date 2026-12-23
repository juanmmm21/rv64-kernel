//! Busca números primos sin soltar el procesador, para ver cómo se lo reparten.

#![no_std]
#![no_main]

use programs::{entry, println};

const DEFAULT_LIMIT: u32 = 200_000;
const REPORTS: u32 = 4;

entry!(main);

fn main(arguments: &str) -> usize {
    let limit = match arguments.trim() {
        "" => DEFAULT_LIMIT,
        text => match text.parse() {
            Ok(limit) => limit,
            Err(_) => {
                println!("usage: primes [limit]");
                return 1;
            }
        },
    };
    let mut found = 0;
    let mut checked = 0;
    for report in 1..=REPORTS {
        let end = (u64::from(limit) * u64::from(report) / u64::from(REPORTS)) as u32;
        found += (checked..end).filter(|number| is_prime(*number)).count();
        checked = end;
        println!("primes: {found} below {end}");
    }
    0
}

fn is_prime(number: u32) -> bool {
    number >= 2
        && (2..)
            .take_while(|divisor| u64::from(*divisor) * u64::from(*divisor) <= u64::from(number))
            .all(|divisor| !number.is_multiple_of(divisor))
}
