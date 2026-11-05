// SPDX-License-Identifier: MIT
// SPDX-FileCopyrightText: Copyright (c) 2025 Asymptotic Inc.
// SPDX-FileCopyrightText: Copyright (c) 2025 Sanchayan Maity

use std::io;

pub fn result_from(res: i32) -> io::Result<i32> {
    if res >= 0 {
        Ok(res)
    } else {
        Err(io::Error::from_raw_os_error(-res))
    }
}

pub fn from_result(res: io::Result<i32>) -> i32 {
    match res {
        Ok(r) => r,
        Err(e) => -e.raw_os_error().unwrap_or(-1),
    }
}
