// The approximate minimum degree ordering AMD, a port to Rust of AMD 3.3.4 of SuiteSparse
// (`amd_order`, `amd_valid`, `amd_preprocess`, `amd_aat`, `amd_1`, `amd_2`, `amd_postorder` and
// `amd_post_tree` of SuiteSparse v7.14.1, the `int32_t` variant without debugging and without
// the statistics of `Info` other than the number of dense rows and garbage collections).
//
// AMD, Copyright (c) 1996-2022, Timothy A. Davis, Patrick R. Amestoy, and Iain S. Duff.
// All Rights Reserved.
// SPDX-License-Identifier: BSD-3-Clause
//
// Redistribution and use in source and binary forms, with or without modification, are
// permitted provided that the following conditions are met:
//     * Redistributions of source code must retain the above copyright notice, this list of
//       conditions and the following disclaimer.
//     * Redistributions in binary form must reproduce the above copyright notice, this list of
//       conditions and the following disclaimer in the documentation and/or other materials
//       provided with the distribution.
//     * Neither the name of the organizations to which the authors are affiliated, nor the
//       names of its contributors may be used to endorse or promote products derived from this
//       software without specific prior written permission.
//
// THIS SOFTWARE IS PROVIDED BY THE COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR
// IMPLIED WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY
// AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDERS
// BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES
// (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE,
// DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY,
// WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN
// ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.

//! The approximate minimum degree ordering AMD (Amestoy, Davis and Duff, SIAM J. Matrix Anal.
//! Appl. 17(4), 1996, and ACM TOMS 30(3), 2004, "Algorithm 837: AMD, an approximate minimum
//! degree ordering algorithm"), ported line by line from the C of AMD 3.3.4 (SuiteSparse
//! v7.14.1) with its default settings: rows of `A + A^T` with more than `10 sqrt(n)` entries
//! (at least 16) are dense and ordered last, and absorption is aggressive.
//!
//! The port gives the permutation of the C bit for bit on every input: the same arithmetic on
//! 32-bit indices, the same size of the workspace and so the garbage collections at the same
//! steps, the same hash of a supervariable and the same order of every scan. The input may be
//! jumbled (rows unsorted or twice within a column), which the C sorts and deduplicates first
//! by transposing (`amd_preprocess`), and so does the port.

// the loops index as the ones of the C do, which keeps the port comparable line by line
#![allow(clippy::needless_range_loop)]

use crate::Ordering;

/// The marker of an empty entry, `EMPTY` of the C.
const EMPTY: i32 = -1;

/// `Control[AMD_DENSE]` of the default settings: a row of `A + A^T` is dense above `10
/// sqrt(n)` entries.
const DENSE: f64 = 10.0;

/// "Negation about -1" of the C (`FLIP`), which marks an index: `flip(flip(i)) == i`,
/// `flip(EMPTY) == EMPTY`.
#[inline(always)]
fn flip(i: i32) -> i32 {
    -i - 2
}

/// An index of the C (a non-negative `Int`) as the index of a slice.
#[inline(always)]
fn u(i: i32) -> usize {
    i as usize
}

/// The return values of `amd_order`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AmdStatus {
    /// `AMD_OK`: ordered.
    Ok,
    /// `AMD_OK_BUT_JUMBLED`: ordered, the input had unsorted or duplicate rows in a column.
    OkButJumbled,
    /// `AMD_INVALID`: the pattern is no CSC pattern of an `n` by `n` matrix (or a slice is too
    /// short), `perm` is not written.
    Invalid,
    /// `AMD_OUT_OF_MEMORY`: the problem is too large for 32-bit indices, `perm` is not written.
    OutOfMemory,
}

/// The result of [`Amd::order_info`]: the status and two statistics of `Info` of the C.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AmdInfo {
    /// The return value of `amd_order`.
    pub status: AmdStatus,
    /// `Info[AMD_NDENSE]`: the number of dense rows of `A + A^T`, ordered last.
    pub ndense: usize,
    /// `Info[AMD_NCMPA]`: the number of garbage collections of the workspace.
    pub ncmpa: usize,
}

/// The fill-reducing ordering AMD, a port of `amd_order` of SuiteSparse with its default
/// settings, which keeps its workspace from one ordering to the next.
#[derive(Debug, Clone, Default)]
pub struct Amd {
    /// The integer workspace of an ordering: `Len`, `Pinv`, the sorted copy of a jumbled input
    /// and `S` of the C, allocated once per call there.
    work: Vec<i32>,
}

impl Amd {
    /// An ordering with an empty workspace.
    pub fn new() -> Amd {
        Amd::default()
    }

    /// `amd_order(n, colptr, rowind, perm, NULL, Info)`: writes into `perm[..n]` the AMD
    /// ordering of the pattern of `A + A^T` of the `n` by `n` CSC pattern `colptr` (at least
    /// `n + 1` entries), `rowind` (at least `colptr[n]` entries), `perm[new] = old`.
    pub fn order_info(
        &mut self,
        n: usize,
        colptr: &[i32],
        rowind: &[i32],
        perm: &mut [i32],
    ) -> AmdInfo {
        let mut info = AmdInfo {
            status: AmdStatus::Ok,
            ndense: 0,
            ncmpa: 0,
        };
        info.status = self.order_into(n, colptr, rowind, perm, &mut info);
        info
    }

    /// `AMD_order`.
    fn order_into(
        &mut self,
        n: usize,
        ap: &[i32],
        ai: &[i32],
        p: &mut [i32],
        info: &mut AmdInfo,
    ) -> AmdStatus {
        // the arguments exist (the null pointers of the C) and n is an `Int`
        if i32::try_from(n).is_err() || p.len() < n {
            return AmdStatus::Invalid;
        }
        if n == 0 {
            return AmdStatus::Ok;
        }
        if ap.len() <= n {
            return AmdStatus::Invalid;
        }
        let nz = ap[n];
        if nz < 0 {
            return AmdStatus::Invalid;
        }
        // n or nz would overflow an integer (`Int_MAX / sizeof (Int)`)
        let limit = (i32::MAX / 4) as usize;
        if n >= limit || u(nz) >= limit {
            return AmdStatus::OutOfMemory;
        }
        if ai.len() < u(nz) {
            return AmdStatus::Invalid;
        }
        let status = valid(n, ap, ai);
        if status == AmdStatus::Invalid {
            return AmdStatus::Invalid;
        }
        let jumbled = status == AmdStatus::OkButJumbled;
        let nz = u(nz);

        // Len and Pinv, then the sorted transpose Rp, Ri of a jumbled input
        let base = 2 * n + if jumbled { n + 1 + nz } else { 0 };
        self.work.clear();
        self.work.resize(base, 0);
        let nzaat = {
            let (len, rest) = self.work.split_at_mut(n);
            let (pinv, rest) = rest.split_at_mut(n);
            let (cp, ci): (&[i32], &[i32]) = if jumbled {
                let (rp, ri) = rest.split_at_mut(n + 1);
                preprocess(n, ap, ai, rp, ri, len, pinv);
                (rp, ri)
            } else {
                (ap, ai)
            };
            aat(n, cp, ci, len, p)
        };

        // the matrix, elbow room of a fifth of it and seven vectors of n (six of work, one of
        // elbow room), as the C sizes `S`; it carries 32-bit indices, `slen` is an `Int` of
        // `AMD_1`
        let slen = nzaat as u64 + nzaat as u64 / 5 + 7 * n as u64;
        if slen > i32::MAX as u64 {
            return AmdStatus::OutOfMemory;
        }
        let slen = slen as usize;
        self.work.resize(base + slen, 0);
        let (len, rest) = self.work.split_at_mut(n);
        let (pinv, rest) = rest.split_at_mut(n);
        let (sorted, s) = rest.split_at_mut(base - 2 * n);
        let (cp, ci): (&[i32], &[i32]) = if jumbled {
            let (rp, ri) = sorted.split_at(n + 1);
            (rp, ri)
        } else {
            (ap, ai)
        };
        amd_1(n, cp, ci, &mut p[..n], pinv, len, slen, s, info);
        status
    }
}

impl Ordering for Amd {
    fn order(&mut self, n: usize, colptr: &[i32], rowind: &[i32], perm: &mut [i32]) -> bool {
        matches!(
            self.order_info(n, colptr, rowind, perm).status,
            AmdStatus::Ok | AmdStatus::OkButJumbled
        )
    }
}

/// `AMD_valid` of an `n` by `n` pattern: invalid, jumbled (a row unsorted or twice within a
/// column) or ok. `ai` has at least `ap[n]` entries.
fn valid(n: usize, ap: &[i32], ai: &[i32]) -> AmdStatus {
    let nz = ap[n];
    if ap[0] != 0 || nz < 0 {
        return AmdStatus::Invalid;
    }
    let mut result = AmdStatus::Ok;
    for j in 0..n {
        let (p1, p2) = (ap[j], ap[j + 1]);
        // a column beyond `nz` makes a later pointer descend, which the C finds invalid when it
        // reaches it (reading past the row indices before); the result is the same
        if p1 > p2 || p2 > nz {
            return AmdStatus::Invalid;
        }
        let mut ilast = EMPTY;
        for &i in &ai[u(p1)..u(p2)] {
            if i < 0 || u(i) >= n {
                return AmdStatus::Invalid;
            }
            if i <= ilast {
                result = AmdStatus::OkButJumbled;
            }
            ilast = i;
        }
    }
    result
}

/// `AMD_preprocess`: the sorted pattern of `A^T` without duplicates in `rp`, `ri`, with the
/// workspaces `w` and `flag` of `n`.
fn preprocess(
    n: usize,
    ap: &[i32],
    ai: &[i32],
    rp: &mut [i32],
    ri: &mut [i32],
    w: &mut [i32],
    flag: &mut [i32],
) {
    // the entries of every row of A, without duplicates
    for i in 0..n {
        w[i] = 0;
        flag[i] = EMPTY;
    }
    for j in 0..n {
        for &i in &ai[u(ap[j])..u(ap[j + 1])] {
            if flag[u(i)] != j as i32 {
                w[u(i)] += 1;
                flag[u(i)] = j as i32;
            }
        }
    }
    // the row pointers of R
    rp[0] = 0;
    for i in 0..n {
        rp[i + 1] = rp[i] + w[i];
    }
    for i in 0..n {
        w[i] = rp[i];
        flag[i] = EMPTY;
    }
    // R, the row form of the pattern of A
    for j in 0..n {
        for &i in &ai[u(ap[j])..u(ap[j + 1])] {
            if flag[u(i)] != j as i32 {
                ri[u(w[u(i)])] = j as i32;
                w[u(i)] += 1;
                flag[u(i)] = j as i32;
            }
        }
    }
}

/// `AMD_aat`: the number of entries of every column of `A + A^T` without the diagonal into
/// `len` and their sum, with the workspace `tp` of `n`. The pattern is sorted and free of
/// duplicates.
fn aat(n: usize, ap: &[i32], ai: &[i32], len: &mut [i32], tp: &mut [i32]) -> usize {
    for l in len[..n].iter_mut() {
        *l = 0;
    }
    for k in 0..n {
        let p2 = ap[k + 1];
        // A + A^T
        let mut p = ap[k];
        while p < p2 {
            // the upper triangular part of A
            let j = ai[u(p)];
            if u(j) < k {
                // A(j,k) in the strictly upper triangular part: A(j,k) and A(k,j)
                len[u(j)] += 1;
                len[k] += 1;
                p += 1;
            } else if u(j) == k {
                // the diagonal
                p += 1;
                break;
            } else {
                // the first entry below the diagonal
                break;
            }
            // the lower triangular part of column j up to row k, from where the last scan
            // of it stopped
            let pj2 = ap[u(j) + 1];
            let mut pj = tp[u(j)];
            while pj < pj2 {
                let i = ai[u(pj)];
                if u(i) < k {
                    // A(i,j) only in the lower part: A(i,j) and A(j,i)
                    len[u(i)] += 1;
                    len[u(j)] += 1;
                    pj += 1;
                } else if u(i) == k {
                    // A(k,j) in the lower and A(j,k) in the upper part
                    pj += 1;
                    break;
                } else {
                    // for a later k
                    break;
                }
            }
            tp[u(j)] = pj;
        }
        // tp[k], the entry below the diagonal of column k
        tp[k] = p;
    }
    // the entries left in the lower parts
    for j in 0..n {
        for &i in &ai[u(tp[j])..u(ap[j + 1])] {
            len[u(i)] += 1;
            len[j] += 1;
        }
    }
    len[..n].iter().map(|&l| l as usize).sum()
}

/// `AMD_1`: builds the pattern of `A + A^T` without the diagonal in the workspace `s` of
/// `slen` entries (the vectors `Pe`, `Nv`, `Head`, `Elen`, `Degree`, `W` of `n` and `Iw` of the
/// rest) and orders it with [`amd_2`]: `p` the permutation, `pinv` workspace, `len` the counts of
/// [`aat`] on input.
#[allow(clippy::too_many_arguments)]
fn amd_1(
    n: usize,
    ap: &[i32],
    ai: &[i32],
    p: &mut [i32],
    pinv: &mut [i32],
    len: &mut [i32],
    slen: usize,
    s: &mut [i32],
    info: &mut AmdInfo,
) {
    let iwlen = slen - 6 * n;
    let (pe, rest) = s.split_at_mut(n);
    let (nv, rest) = rest.split_at_mut(n);
    let (head, rest) = rest.split_at_mut(n);
    let (elen, rest) = rest.split_at_mut(n);
    let (degree, rest) = rest.split_at_mut(n);
    let (w, rest) = rest.split_at_mut(n);
    let iw = &mut rest[..iwlen];

    // the pointers of A + A^T, Nv and W the workspaces Sp and Tp
    let (sp, tp) = (nv, w);
    let mut pfree = 0i32;
    for j in 0..n {
        pe[j] = pfree;
        sp[j] = pfree;
        pfree += len[j];
    }

    for k in 0..n {
        let k32 = k as i32;
        let p2 = ap[k + 1];
        let mut pp = ap[k];
        while pp < p2 {
            // the upper triangular part of A
            let j = ai[u(pp)];
            if j < k32 {
                // A(j,k) in the strictly upper triangular part
                iw[u(sp[u(j)])] = k32;
                sp[u(j)] += 1;
                iw[u(sp[k])] = j;
                sp[k] += 1;
                pp += 1;
            } else if j == k32 {
                // the diagonal
                pp += 1;
                break;
            } else {
                // the first entry below the diagonal
                break;
            }
            // the lower triangular part of column j up to row k, from where the last scan
            // of it stopped
            let pj2 = ap[u(j) + 1];
            let mut pj = tp[u(j)];
            while pj < pj2 {
                let i = ai[u(pj)];
                if i < k32 {
                    // A(i,j) only in the lower part
                    iw[u(sp[u(i)])] = j;
                    sp[u(i)] += 1;
                    iw[u(sp[u(j)])] = i;
                    sp[u(j)] += 1;
                    pj += 1;
                } else if i == k32 {
                    // A(k,j) in the lower and A(j,k) in the upper part
                    pj += 1;
                    break;
                } else {
                    // for a later k
                    break;
                }
            }
            tp[u(j)] = pj;
        }
        tp[k] = pp;
    }
    // the entries left in the lower parts
    for j in 0..n {
        for pj in tp[j]..ap[j + 1] {
            let i = ai[u(pj)];
            iw[u(sp[u(i)])] = j as i32;
            sp[u(i)] += 1;
            iw[u(sp[j])] = i;
            sp[j] += 1;
        }
    }

    let (nv, w) = (sp, tp);
    amd_2(
        n as i32,
        pe,
        iw,
        len,
        iwlen as i32,
        pfree,
        nv,
        pinv,
        p,
        head,
        elen,
        degree,
        w,
        info,
    );
}

/// `clear_flag` of `amd_2`: resets `w` where `wflg` would overflow.
fn clear_flag(wflg: i32, wbig: i32, w: &mut [i32]) -> i32 {
    if !(2..wbig).contains(&wflg) {
        for x in w.iter_mut() {
            if *x != 0 {
                *x = 1;
            }
        }
        return 2;
    }
    wflg
}

/// `AMD_2`, the ordering of the quotient graph of the pattern `pe`, `len`, `iw` (of `iwlen`
/// entries, of which `pfree` are taken) with aggressive absorption: `last` is the
/// permutation, `next` its inverse. The names and the steps are those of the C, whose
/// comments explain the algorithm.
#[allow(clippy::too_many_arguments)]
fn amd_2(
    n: i32,
    pe: &mut [i32],
    iw: &mut [i32],
    len: &mut [i32],
    iwlen: i32,
    mut pfree: i32,
    nv: &mut [i32],
    next: &mut [i32],
    last: &mut [i32],
    head: &mut [i32],
    elen: &mut [i32],
    degree: &mut [i32],
    w: &mut [i32],
    info: &mut AmdInfo,
) {
    let nn = u(n);
    let mut me = EMPTY;
    let mut mindeg = 0i32;
    let mut nel = 0i32;
    let mut lemax = 0i32;

    // the dense threshold, `alpha * sqrt ((double) n)` converted to an `Int` (truncated)
    let mut dense = (DENSE * f64::from(n).sqrt()) as i32;
    dense = dense.max(16);
    dense = dense.min(n);

    // --- initialize the quotient graph ---
    for i in 0..nn {
        last[i] = EMPTY;
        head[i] = EMPTY;
        next[i] = EMPTY;
        nv[i] = 1;
        w[i] = 1;
        elen[i] = 0;
        degree[i] = len[i];
    }
    let wbig = i32::MAX - n;
    let mut wflg = clear_flag(0, wbig, &mut w[..nn]);

    // --- the degree lists, the empty and the dense rows ---
    let mut ndense = 0usize;
    for i in 0..nn {
        let deg = degree[i];
        if deg == 0 {
            // an empty row, eliminated first
            elen[i] = flip(1);
            nel += 1;
            pe[i] = EMPTY;
            w[i] = 0;
        } else if deg > dense {
            // a dense row, ordered last
            ndense += 1;
            nv[i] = 0;
            elen[i] = EMPTY;
            nel += 1;
            pe[i] = EMPTY;
        } else {
            let inext = head[u(deg)];
            if inext != EMPTY {
                last[u(inext)] = i as i32;
            }
            next[i] = inext;
            head[u(deg)] = i as i32;
        }
    }
    info.ndense = ndense;

    while nel < n {
        // --- the pivot of minimum degree ---
        let mut deg = mindeg;
        while deg < n {
            me = head[u(deg)];
            if me != EMPTY {
                break;
            }
            deg += 1;
        }
        mindeg = deg;
        let mu = u(me);
        let inext = next[mu];
        if inext != EMPTY {
            last[u(inext)] = EMPTY;
        }
        head[u(deg)] = inext;
        let elenme = elen[mu];
        let mut nvpiv = nv[mu];
        nel += nvpiv;

        // --- construct the new element ---
        nv[mu] = -nvpiv;
        let mut degme = 0i32;
        let pme1;
        let pme2;
        if elenme == 0 {
            // in place
            pme1 = pe[mu];
            let mut end = pme1 - 1;
            let mut p = pme1;
            while p < pme1 + len[mu] {
                let i = iw[u(p)];
                let iu = u(i);
                let nvi = nv[iu];
                if nvi > 0 {
                    degme += nvi;
                    nv[iu] = -nvi;
                    end += 1;
                    iw[u(end)] = i;
                    let ilast = last[iu];
                    let inext = next[iu];
                    if inext != EMPTY {
                        last[u(inext)] = ilast;
                    }
                    if ilast != EMPTY {
                        next[u(ilast)] = inext;
                    } else {
                        head[u(degree[iu])] = inext;
                    }
                }
                p += 1;
            }
            pme2 = end;
        } else {
            // at the end of iw
            let mut p = pe[mu];
            let mut start = pfree;
            let slenme = len[mu] - elenme;
            for knt1 in 1..=elenme + 1 {
                let e;
                let mut pj;
                let ln;
                if knt1 > elenme {
                    // the variables of me
                    e = me;
                    pj = p;
                    ln = slenme;
                } else {
                    // the next element of me
                    e = iw[u(p)];
                    p += 1;
                    pj = pe[u(e)];
                    ln = len[u(e)];
                }
                let eu = u(e);
                for knt2 in 1..=ln {
                    let i = iw[u(pj)];
                    pj += 1;
                    let iu = u(i);
                    let nvi = nv[iu];
                    if nvi > 0 {
                        if pfree >= iwlen {
                            // --- compress iw ---
                            pe[mu] = p;
                            len[mu] -= knt1;
                            if len[mu] == 0 {
                                pe[mu] = EMPTY;
                            }
                            pe[eu] = pj;
                            len[eu] = ln - knt2;
                            if len[eu] == 0 {
                                pe[eu] = EMPTY;
                            }
                            info.ncmpa += 1;
                            // the first entry of every list holds its owner
                            for j in 0..nn {
                                let pn = pe[j];
                                if pn >= 0 {
                                    pe[j] = iw[u(pn)];
                                    iw[u(pn)] = flip(j as i32);
                                }
                            }
                            // the lists to the start of iw
                            let mut psrc = 0i32;
                            let mut pdst = 0i32;
                            let pend = start - 1;
                            while psrc <= pend {
                                let j = flip(iw[u(psrc)]);
                                psrc += 1;
                                if j >= 0 {
                                    iw[u(pdst)] = pe[u(j)];
                                    pe[u(j)] = pdst;
                                    pdst += 1;
                                    let lenj = len[u(j)];
                                    for _ in 0..lenj - 1 {
                                        iw[u(pdst)] = iw[u(psrc)];
                                        pdst += 1;
                                        psrc += 1;
                                    }
                                }
                            }
                            // the new element so far behind them
                            let p1 = pdst;
                            for psrc in start..pfree {
                                iw[u(pdst)] = iw[u(psrc)];
                                pdst += 1;
                            }
                            start = p1;
                            pfree = pdst;
                            pj = pe[eu];
                            p = pe[mu];
                        }
                        // i into the new element, out of its degree list
                        degme += nvi;
                        nv[iu] = -nvi;
                        iw[u(pfree)] = i;
                        pfree += 1;
                        let ilast = last[iu];
                        let inext = next[iu];
                        if inext != EMPTY {
                            last[u(inext)] = ilast;
                        }
                        if ilast != EMPTY {
                            next[u(ilast)] = inext;
                        } else {
                            head[u(degree[iu])] = inext;
                        }
                    }
                }
                if e != me {
                    // absorb e into me
                    pe[eu] = flip(me);
                    w[eu] = 0;
                }
            }
            pme1 = start;
            pme2 = pfree - 1;
        }
        degree[mu] = degme;
        pe[mu] = pme1;
        len[mu] = pme2 - pme1 + 1;
        elen[mu] = flip(nvpiv + degme);

        // --- the external degrees |Le \ Lme| of the elements ---
        wflg = clear_flag(wflg, wbig, &mut w[..nn]);
        for pme in pme1..=pme2 {
            let i = u(iw[u(pme)]);
            let eln = elen[i];
            if eln > 0 {
                let nvi = -nv[i];
                let wnvi = wflg - nvi;
                for p in pe[i]..pe[i] + eln {
                    let e = u(iw[u(p)]);
                    let mut we = w[e];
                    if we >= wflg {
                        we -= nvi;
                    } else if we != 0 {
                        we = degree[e] + wnvi;
                    }
                    w[e] = we;
                }
            }
        }

        // --- the degrees of the variables of me, aggressive absorption ---
        for pme in pme1..=pme2 {
            let i = iw[u(pme)];
            let iu = u(i);
            let p1 = pe[iu];
            let p2 = p1 + elen[iu] - 1;
            let mut pn = p1;
            let mut hash = 0u32;
            let mut deg = 0i32;
            for p in p1..=p2 {
                let e = iw[u(p)];
                let we = w[u(e)];
                if we != 0 {
                    let dext = we - wflg;
                    if dext > 0 {
                        deg += dext;
                        iw[u(pn)] = e;
                        pn += 1;
                        hash = hash.wrapping_add(e as u32);
                    } else {
                        // aggressive absorption of e into me
                        pe[u(e)] = flip(me);
                        w[u(e)] = 0;
                    }
                }
            }
            elen[iu] = pn - p1 + 1;
            let p3 = pn;
            let p4 = p1 + len[iu];
            for p in p2 + 1..p4 {
                let j = iw[u(p)];
                let nvj = nv[u(j)];
                if nvj > 0 {
                    deg += nvj;
                    iw[u(pn)] = j;
                    pn += 1;
                    hash = hash.wrapping_add(j as u32);
                }
            }
            if elen[iu] == 1 && p3 == pn {
                // mass elimination of i
                pe[iu] = flip(me);
                let nvi = -nv[iu];
                degme -= nvi;
                nvpiv += nvi;
                nel += nvi;
                nv[iu] = 0;
                elen[iu] = EMPTY;
            } else {
                degree[iu] = degree[iu].min(deg);
                // me first in the list of i, its first element last
                iw[u(pn)] = iw[u(p3)];
                iw[u(p3)] = iw[u(p1)];
                iw[u(p1)] = me;
                len[iu] = pn - p1 + 1;
                // i into its hash bucket
                hash %= n as u32;
                let hu = hash as usize;
                let j = head[hu];
                if j <= EMPTY {
                    next[iu] = flip(j);
                    head[hu] = flip(i);
                } else {
                    next[iu] = last[u(j)];
                    last[u(j)] = i;
                }
                last[iu] = hash as i32;
            }
        }
        degree[mu] = degme;
        lemax = lemax.max(degme);
        wflg += lemax;
        wflg = clear_flag(wflg, wbig, &mut w[..nn]);

        // --- supervariable detection ---
        for pme in pme1..=pme2 {
            let mut i = iw[u(pme)];
            if nv[u(i)] < 0 {
                let hu = u(last[u(i)]);
                let j = head[hu];
                if j == EMPTY {
                    i = EMPTY;
                } else if j < EMPTY {
                    i = flip(j);
                    head[hu] = EMPTY;
                } else {
                    i = last[u(j)];
                    last[u(j)] = EMPTY;
                }
                while i != EMPTY && next[u(i)] != EMPTY {
                    let iu = u(i);
                    let ln = len[iu];
                    let eln = elen[iu];
                    for p in pe[iu] + 1..pe[iu] + ln {
                        w[u(iw[u(p)])] = wflg;
                    }
                    let mut jlast = i;
                    let mut j = next[iu];
                    while j != EMPTY {
                        let ju = u(j);
                        let mut ok = len[ju] == ln && elen[ju] == eln;
                        let mut p = pe[ju] + 1;
                        while ok && p < pe[ju] + ln {
                            if w[u(iw[u(p)])] != wflg {
                                ok = false;
                            }
                            p += 1;
                        }
                        if ok {
                            // j into the supervariable i
                            pe[ju] = flip(i);
                            nv[iu] += nv[ju];
                            nv[ju] = 0;
                            elen[ju] = EMPTY;
                            j = next[ju];
                            next[u(jlast)] = j;
                        } else {
                            jlast = j;
                            j = next[ju];
                        }
                    }
                    wflg += 1;
                    i = next[iu];
                }
            }
        }

        // --- the degree lists of the variables of me, the new element finished ---
        let mut p = pme1;
        let nleft = n - nel;
        for pme in pme1..=pme2 {
            let i = iw[u(pme)];
            let iu = u(i);
            let nvi = -nv[iu];
            if nvi > 0 {
                nv[iu] = nvi;
                let mut deg = degree[iu] + degme - nvi;
                deg = deg.min(nleft - nvi);
                let inext = head[u(deg)];
                if inext != EMPTY {
                    last[u(inext)] = i;
                }
                next[iu] = inext;
                last[iu] = EMPTY;
                head[u(deg)] = i;
                mindeg = mindeg.min(deg);
                degree[iu] = deg;
                iw[u(p)] = i;
                p += 1;
            }
        }
        nv[mu] = nvpiv;
        len[mu] = p - pme1;
        if len[mu] == 0 {
            pe[mu] = EMPTY;
            w[mu] = 0;
        }
        if elenme != 0 {
            pfree = p;
        }
    }

    // --- the assembly tree and the postorder ---
    for x in pe[..nn].iter_mut() {
        *x = flip(*x);
    }
    for x in elen[..nn].iter_mut() {
        *x = flip(*x);
    }
    // every non-principal variable to the element which eliminated it
    for i in 0..nn {
        if nv[i] == 0 {
            let mut j = pe[i];
            if j == EMPTY {
                continue;
            }
            while nv[u(j)] == 0 {
                j = pe[u(j)];
            }
            let e = j;
            let mut j = i as i32;
            while nv[u(j)] == 0 {
                let jnext = pe[u(j)];
                pe[u(j)] = e;
                j = jnext;
            }
        }
    }
    postorder(nn, pe, nv, elen, w, head, next, last);
    // the permutation from the postorder of the elements
    for k in 0..nn {
        head[k] = EMPTY;
        next[k] = EMPTY;
    }
    for e in 0..nn {
        let k = w[e];
        if k != EMPTY {
            head[u(k)] = e as i32;
        }
    }
    nel = 0;
    for k in 0..nn {
        let e = head[k];
        if e == EMPTY {
            break;
        }
        next[u(e)] = nel;
        nel += nv[u(e)];
    }
    for i in 0..nn {
        if nv[i] == 0 {
            let e = pe[i];
            if e != EMPTY {
                next[i] = next[u(e)];
                next[u(e)] += 1;
            } else {
                // a dense row
                next[i] = nel;
                nel += 1;
            }
        }
    }
    for i in 0..nn {
        let k = next[i];
        last[u(k)] = i as i32;
    }
}

/// `AMD_postorder`: the postorder `order` of the assembly tree `parent` of the elements
/// (`nv > 0`), the child of the largest front `fsize` last, with the workspaces `child`,
/// `sibling` and `stack`.
#[allow(clippy::too_many_arguments)]
fn postorder(
    nn: usize,
    parent: &[i32],
    nv: &[i32],
    fsize: &[i32],
    order: &mut [i32],
    child: &mut [i32],
    sibling: &mut [i32],
    stack: &mut [i32],
) {
    for j in 0..nn {
        child[j] = EMPTY;
        sibling[j] = EMPTY;
    }
    // the children of every element, in ascending order
    for j in (0..nn).rev() {
        if nv[j] > 0 {
            let parent = parent[j];
            if parent != EMPTY {
                sibling[j] = child[u(parent)];
                child[u(parent)] = j as i32;
            }
        }
    }
    // the child of the largest front (the last of them) to the end of its list
    for i in 0..nn {
        if nv[i] > 0 && child[i] != EMPTY {
            let mut fprev = EMPTY;
            let mut maxfrsize = EMPTY;
            let mut bigfprev = EMPTY;
            let mut bigf = EMPTY;
            let mut f = child[i];
            while f != EMPTY {
                let frsize = fsize[u(f)];
                if frsize >= maxfrsize {
                    maxfrsize = frsize;
                    bigfprev = fprev;
                    bigf = f;
                }
                fprev = f;
                f = sibling[u(f)];
            }
            let fnext = sibling[u(bigf)];
            if fnext != EMPTY {
                if bigfprev == EMPTY {
                    child[i] = fnext;
                } else {
                    sibling[u(bigfprev)] = fnext;
                }
                sibling[u(bigf)] = EMPTY;
                sibling[u(fprev)] = bigf;
            }
        }
    }
    for o in order[..nn].iter_mut() {
        *o = EMPTY;
    }
    let mut k = 0i32;
    for i in 0..nn {
        if parent[i] == EMPTY && nv[i] > 0 {
            k = post_tree(i as i32, k, child, sibling, order, stack);
        }
    }
}

/// `AMD_post_tree`: the postorder of the tree of `root` from `k` on, without recursion.
fn post_tree(
    root: i32,
    mut k: i32,
    child: &mut [i32],
    sibling: &[i32],
    order: &mut [i32],
    stack: &mut [i32],
) -> i32 {
    let mut head = 0i32;
    stack[0] = root;
    while head >= 0 {
        let i = u(stack[u(head)]);
        if child[i] != EMPTY {
            // the children onto the stack, the first on top
            let mut f = child[i];
            while f != EMPTY {
                head += 1;
                f = sibling[u(f)];
            }
            let mut h = head;
            let mut f = child[i];
            while f != EMPTY {
                stack[u(h)] = f;
                h -= 1;
                f = sibling[u(f)];
            }
            child[i] = EMPTY;
        } else {
            // i is a leaf or its subtree is ordered
            head -= 1;
            order[i] = k;
            k += 1;
        }
    }
    k
}
