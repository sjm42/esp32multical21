//! Separates the signature that `sign_ota_image.py` appends to a firmware image.
//!
//! The 80-byte trailer is a DER signature padded with zeros to 72 bytes, its length in one byte, and `MAGIC`.
//! It covers every byte before it. Firmware that predates signing stores the trailer but never reads it.

const MAGIC: &[u8] = b"M21SIG1";
const MAX_SIGNATURE: usize = 72;
const TRAILER: usize = MAX_SIGNATURE + 1 + MAGIC.len();

/// Passes a streamed image on while holding back the bytes that may turn out to be the trailer.
#[derive(Default)]
pub struct SignedImage {
    held: Vec<u8>,
}

impl SignedImage {
    /// Pass on all image bytes that cannot belong to the trailer.
    pub fn push<E>(&mut self, chunk: &[u8], mut sink: impl FnMut(&[u8]) -> Result<(), E>) -> Result<(), E> {
        let ready = (self.held.len() + chunk.len()).saturating_sub(TRAILER);
        let from_held = ready.min(self.held.len());
        let (image, rest) = chunk.split_at(ready - from_held);
        if from_held > 0 {
            sink(&self.held[..from_held])?;
            self.held.drain(..from_held);
        }
        if !image.is_empty() {
            sink(image)?;
        }
        self.held.extend_from_slice(rest);
        Ok(())
    }

    /// Return the DER signature, or pass on the held bytes if the image has none.
    pub fn finish<E>(self, mut sink: impl FnMut(&[u8]) -> Result<(), E>) -> Result<Option<Vec<u8>>, E> {
        if let Some(signature) = parse_trailer(&self.held) {
            return Ok(Some(signature.to_vec()));
        }
        if !self.held.is_empty() {
            sink(&self.held)?;
        }
        Ok(None)
    }
}

fn parse_trailer(trailer: &[u8]) -> Option<&[u8]> {
    if trailer.len() != TRAILER {
        return None;
    }
    let (&length, signature) = trailer.strip_suffix(MAGIC)?.split_last()?;
    signature.get(..usize::from(length)).filter(|bytes| !bytes.is_empty())
}

#[cfg(test)]
mod tests {
    use std::convert::Infallible;

    use super::*;

    fn split(data: &[u8], chunk_size: usize) -> (Vec<u8>, Option<Vec<u8>>) {
        let mut image = Vec::new();
        let mut sink = |bytes: &[u8]| {
            image.extend_from_slice(bytes);
            Ok::<_, Infallible>(())
        };
        let mut signed = SignedImage::default();
        for chunk in data.chunks(chunk_size) {
            let Ok(()) = signed.push(chunk, &mut sink);
        }
        let Ok(signature) = signed.finish(&mut sink);
        (image, signature)
    }

    fn trailer(signature: &[u8]) -> Vec<u8> {
        let mut trailer = signature.to_vec();
        trailer.resize(MAX_SIGNATURE, 0);
        trailer.push(signature.len() as u8);
        trailer.extend_from_slice(MAGIC);
        trailer
    }

    #[test]
    fn splits_signed_images_for_every_chunk_size() {
        let image: Vec<u8> = (0..300_u16).map(|value| value as u8).collect();
        let signature = [0x30; 70];
        let signed = [image.as_slice(), &trailer(&signature)].concat();
        for chunk_size in 1..=signed.len() {
            assert_eq!(split(&signed, chunk_size), (image.clone(), Some(signature.to_vec())));
        }
    }

    #[test]
    fn unsigned_images_pass_through_unchanged() {
        for length in [0, 1, TRAILER - 1, TRAILER, TRAILER + 1, 300] {
            let image = vec![0xA5; length];
            for chunk_size in [1, 7, 79, 80, 81, 4096] {
                assert_eq!(split(&image, chunk_size), (image.clone(), None));
            }
        }
    }

    #[test]
    fn malformed_trailers_are_not_signatures() {
        let mut empty = trailer(&[]);
        assert_eq!(split(&empty, 16).1, None);
        empty[MAX_SIGNATURE] = MAX_SIGNATURE as u8 + 1;
        assert_eq!(split(&empty, 16).1, None);
    }
}
