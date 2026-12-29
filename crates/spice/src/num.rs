//! Small number types: complex, and a value that carries its slopes.

use std::ops::{Add, Div, Mul, Neg, Sub};

/// J/K and C, the exact SI values.
pub(crate) const BOLTZMANN: f64 = 1.380_649e-23;
pub(crate) const CHARGE: f64 = 1.602_176_634e-19;

/// A complex number.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct C64 {
    pub re: f64,
    pub im: f64,
}

impl C64 {
    pub const fn new(re: f64, im: f64) -> C64 {
        C64 { re, im }
    }
    pub const fn real(re: f64) -> C64 {
        C64 { re, im: 0.0 }
    }
    /// From a size and an angle in degrees.
    pub fn polar(mag: f64, degrees: f64) -> C64 {
        let r = degrees.to_radians();
        C64 { re: mag * r.cos(), im: mag * r.sin() }
    }
    pub fn abs(self) -> f64 {
        self.re.hypot(self.im)
    }
    /// The angle in radians.
    pub fn arg(self) -> f64 {
        self.im.atan2(self.re)
    }
    /// The size in decibels.
    pub fn db(self) -> f64 {
        20.0 * self.abs().log10()
    }
    /// The angle in degrees.
    pub fn degrees(self) -> f64 {
        self.arg().to_degrees()
    }
}

impl Add for C64 {
    type Output = C64;
    fn add(self, o: C64) -> C64 {
        C64 { re: self.re + o.re, im: self.im + o.im }
    }
}
impl Sub for C64 {
    type Output = C64;
    fn sub(self, o: C64) -> C64 {
        C64 { re: self.re - o.re, im: self.im - o.im }
    }
}
impl Neg for C64 {
    type Output = C64;
    fn neg(self) -> C64 {
        C64 { re: -self.re, im: -self.im }
    }
}
impl Mul for C64 {
    type Output = C64;
    fn mul(self, o: C64) -> C64 {
        C64 { re: self.re * o.re - self.im * o.im, im: self.re * o.im + self.im * o.re }
    }
}
impl Mul<f64> for C64 {
    type Output = C64;
    fn mul(self, o: f64) -> C64 {
        C64 { re: self.re * o, im: self.im * o }
    }
}
impl Div for C64 {
    type Output = C64;
    /// Smith's method, so very large and very small parts do not overflow.
    fn div(self, o: C64) -> C64 {
        if o.re.abs() >= o.im.abs() {
            let r = o.im / o.re;
            let d = o.re + o.im * r;
            C64 { re: (self.re + self.im * r) / d, im: (self.im - self.re * r) / d }
        } else {
            let r = o.re / o.im;
            let d = o.re * r + o.im;
            C64 { re: (self.re * r + self.im) / d, im: (self.im * r - self.re) / d }
        }
    }
}

/// What the linear solver needs from a number.
pub(crate) trait Scalar:
    Copy + Default + PartialEq + Add<Output = Self> + Sub<Output = Self> + Mul<Output = Self> + Div<Output = Self> + std::fmt::Debug
{
    fn size(self) -> f64;
    fn from_real(v: f64) -> Self;
}
impl Scalar for f64 {
    fn size(self) -> f64 {
        self.abs()
    }
    fn from_real(v: f64) -> f64 {
        v
    }
}
impl Scalar for C64 {
    fn size(self) -> f64 {
        self.abs()
    }
    fn from_real(v: f64) -> C64 {
        C64::real(v)
    }
}

/// A value with its slopes along `N` inputs. Device equations are written once with this type
/// and the slopes come out exact, so a wrong hand-made derivative cannot slip in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Dual<const N: usize> {
    pub v: f64,
    pub d: [f64; N],
}

impl<const N: usize> Dual<N> {
    pub fn con(v: f64) -> Self {
        Dual { v, d: [0.0; N] }
    }
    pub fn var(v: f64, i: usize) -> Self {
        let mut d = [0.0; N];
        d[i] = 1.0;
        Dual { v, d }
    }
    /// A function of this value: the new value and its slope.
    pub fn map(self, v: f64, slope: f64) -> Self {
        let mut d = self.d;
        for x in &mut d {
            *x *= slope;
        }
        Dual { v, d }
    }
    pub fn exp(self) -> Self {
        let (v, d) = crate::expr::safe_exp(self.v);
        self.map(v, d)
    }
    pub fn sqrt(self) -> Self {
        let s = self.v.max(0.0).sqrt();
        self.map(s, if s > 0.0 { 0.5 / s } else { 0.0 })
    }
}

impl<const N: usize> Add for Dual<N> {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Dual { v: self.v + o.v, d: std::array::from_fn(|i| self.d[i] + o.d[i]) }
    }
}
impl<const N: usize> Sub for Dual<N> {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Dual { v: self.v - o.v, d: std::array::from_fn(|i| self.d[i] - o.d[i]) }
    }
}
impl<const N: usize> Mul for Dual<N> {
    type Output = Self;
    fn mul(self, o: Self) -> Self {
        Dual { v: self.v * o.v, d: std::array::from_fn(|i| self.d[i] * o.v + self.v * o.d[i]) }
    }
}
impl<const N: usize> Div for Dual<N> {
    type Output = Self;
    fn div(self, o: Self) -> Self {
        let q = self.v / o.v;
        Dual { v: q, d: std::array::from_fn(|i| (self.d[i] - q * o.d[i]) / o.v) }
    }
}
impl<const N: usize> Neg for Dual<N> {
    type Output = Self;
    fn neg(self) -> Self {
        self.map(-self.v, -1.0)
    }
}
impl<const N: usize> Add<f64> for Dual<N> {
    type Output = Self;
    fn add(self, o: f64) -> Self {
        Dual { v: self.v + o, d: self.d }
    }
}
impl<const N: usize> Sub<f64> for Dual<N> {
    type Output = Self;
    fn sub(self, o: f64) -> Self {
        Dual { v: self.v - o, d: self.d }
    }
}
impl<const N: usize> Mul<f64> for Dual<N> {
    type Output = Self;
    fn mul(self, o: f64) -> Self {
        self.map(self.v * o, o)
    }
}
impl<const N: usize> Div<f64> for Dual<N> {
    type Output = Self;
    fn div(self, o: f64) -> Self {
        self.map(self.v / o, 1.0 / o)
    }
}
