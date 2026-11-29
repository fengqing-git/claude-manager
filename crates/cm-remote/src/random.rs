use zeroize::Zeroizing;

use crate::error::Error;

pub(crate) fn secret_bytes<const N: usize>() -> Result<Zeroizing<[u8; N]>, Error> {
    let mut bytes = Zeroizing::new([0u8; N]);
    getrandom::fill(bytes.as_mut_slice()).map_err(Error::Random)?;
    Ok(bytes)
}

/// For identifiers that only need to be unique, never secret.
pub(crate) fn public_bytes<const N: usize>() -> Result<[u8; N], Error> {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).map_err(Error::Random)?;
    Ok(bytes)
}

/// For public keys: the copy is not wiped. A secret goes through [`exact_secret`].
pub(crate) fn exact<const N: usize>(bytes: &[u8]) -> Result<[u8; N], Error> {
    check_len::<N>(bytes)?;
    let mut exact = [0u8; N];
    exact.copy_from_slice(bytes);
    Ok(exact)
}

/// Copies a secret straight into memory that is wiped when dropped, leaving no copy behind.
pub(crate) fn exact_secret<const N: usize>(bytes: &[u8]) -> Result<Zeroizing<[u8; N]>, Error> {
    check_len::<N>(bytes)?;
    let mut exact = Zeroizing::new([0u8; N]);
    exact.copy_from_slice(bytes);
    Ok(exact)
}

fn check_len<const N: usize>(bytes: &[u8]) -> Result<(), Error> {
    if bytes.len() == N {
        Ok(())
    } else {
        Err(Error::KeyLength {
            expected: N,
            actual: bytes.len(),
        })
    }
}
