use std::borrow::Cow;
use std::cmp::Ordering;

use parsio::{DepthAwareReaderGuard, Read as _};

use crate::{
    TlsplDeserialize, TlsplSerialize, TlsplSize,
    error::{TlsplReadError, TlsplReadResult, TlsplWriteResult},
    types::ContentLengthLength,
};

#[inline]
fn cl<T: TlsplSize>(slice: &[T]) -> usize {
    slice.iter().map(T::tlspl_serialized_len).sum()
}

fn content_length_sanity_check(
    decl_len: usize,
    before_after: Option<(usize, usize)>,
    amt_read: usize,
) -> TlsplReadResult<()> {
    // Sanity checks on lengths
    if let Some((before, after)) = before_after {
        let got = before.saturating_sub(after);
        if got != decl_len {
            return Err(TlsplReadError::ContentLengthMismatch {
                expected: decl_len,
                got,
            });
        }
    } else if amt_read != decl_len {
        return Err(TlsplReadError::ContentLengthMismatch {
            expected: decl_len,
            got: amt_read, // that's the declared sum (tlspl_serialized_len) so don't trust it too much
        });
    }

    Ok(())
}

impl<T: TlsplSize> TlsplSize for &[T] {
    #[inline]
    fn tlspl_serialized_len(&self) -> usize {
        let cl = cl(self);
        ContentLengthLength::from_content_len(cl) as u8 as usize + cl
    }
}

impl<'a, T: TlsplSize> TlsplSize for Cow<'a, [T]>
where
    [T]: ToOwned,
{
    #[inline]
    fn tlspl_serialized_len(&self) -> usize {
        (&**self).tlspl_serialized_len()
    }
}

impl<T: TlsplSize> TlsplSize for Vec<T> {
    #[inline]
    fn tlspl_serialized_len(&self) -> usize {
        self.as_slice().tlspl_serialized_len()
    }
}

impl<T: TlsplSerialize> TlsplSerialize for &[T] {
    #[inline]
    fn tlspl_serialize_to<W: crate::io::Write>(&self, writer: &mut W) -> TlsplWriteResult<usize> {
        let cl = cl(self);
        let cl_len = ContentLengthLength::from_content_len(cl);
        let written = self
            .iter()
            .try_fold(cl_len.write_content_len(cl, writer)?, |acc, item| {
                item.tlspl_serialize_to(writer).map(|il| acc + il)
            })?;

        debug_assert_eq!(written, self.tlspl_serialized_len(), "Write mismatch");

        Ok(written)
    }
}

impl<'tlspl, T: TlsplDeserialize<'tlspl> + 'tlspl> TlsplDeserialize<'tlspl> for Cow<'tlspl, [T]>
where
    [T]: ToOwned<Owned = Vec<T>>,
{
    #[inline]
    fn tlspl_deserialize_from<'a, R: crate::io::Read<'tlspl>>(
        reader: &mut DepthAwareReaderGuard<'_, R>,
    ) -> TlsplReadResult<Self>
    where
        Self: Sized + 'tlspl,
    {
        Vec::<T>::tlspl_deserialize_from(reader).map(Cow::Owned)
    }
}

impl<'a, T: TlsplSerialize> TlsplSerialize for Cow<'a, [T]>
where
    [T]: ToOwned<Owned = Vec<T>>,
{
    #[inline]
    fn tlspl_serialize_to<W: crate::io::Write>(&self, writer: &mut W) -> TlsplWriteResult<usize> {
        match self {
            Cow::Borrowed(slice) => slice.tlspl_serialize_to(writer),
            Cow::Owned(vec) => vec.tlspl_serialize_to(writer),
        }
    }
}

impl<T: TlsplSerialize> TlsplSerialize for Vec<T> {
    #[inline]
    fn tlspl_serialize_to<W: crate::io::Write>(&self, writer: &mut W) -> TlsplWriteResult<usize> {
        self.as_slice().tlspl_serialize_to(writer)
    }
}

impl<'tlspl, T: TlsplDeserialize<'tlspl> + 'tlspl> TlsplDeserialize<'tlspl> for Vec<T> {
    #[inline]
    fn tlspl_deserialize_from<'a, R: crate::io::Read<'tlspl>>(
        reader: &mut DepthAwareReaderGuard<'_, R>,
    ) -> TlsplReadResult<Self>
    where
        Self: Sized + 'tlspl,
    {
        let length = ContentLengthLength::read_content_len_available(reader)?;
        let mut values = Vec::with_capacity(4);
        let before = reader.remaining();
        let mut reader = reader.enter()?;
        let mut amt_read = 0usize;
        while amt_read < length {
            let prev = amt_read;
            let item = T::tlspl_deserialize_from(&mut reader)?;
            amt_read += item.tlspl_serialized_len();
            if amt_read == prev {
                return Err(TlsplReadError::ZeroSizedCollectionElement);
            }

            values.push(item);
        }

        content_length_sanity_check(length, before.zip(reader.remaining()), amt_read)?;

        Ok(values)
    }
}

impl<V: TlsplSize> TlsplSize for std::collections::HashSet<V> {
    #[inline]
    fn tlspl_serialized_len(&self) -> usize {
        let cl = self.iter().map(V::tlspl_serialized_len).sum();
        ContentLengthLength::from_content_len(cl) as u8 as usize + cl
    }
}

impl<V: TlsplSerialize> TlsplSerialize for std::collections::HashSet<V> {
    #[inline]
    fn tlspl_serialize_to<W: parsio::Write>(&self, writer: &mut W) -> TlsplWriteResult<usize> {
        let cl = self.iter().map(V::tlspl_serialized_len).sum();
        let cl_len = ContentLengthLength::from_content_len(cl);
        let written = self
            .iter()
            .try_fold(cl_len.write_content_len(cl, writer)?, |acc, item| {
                item.tlspl_serialize_to(writer).map(|il| acc + il)
            })?;

        debug_assert_eq!(written, self.tlspl_serialized_len(), "Write mismatch");

        Ok(written)
    }
}

impl<'tlspl, V: TlsplDeserialize<'tlspl> + std::hash::Hash + Eq + 'tlspl> TlsplDeserialize<'tlspl>
    for std::collections::HashSet<V>
{
    #[inline]
    fn tlspl_deserialize_from<'a, R: parsio::Read<'tlspl>>(
        reader: &mut DepthAwareReaderGuard<'_, R>,
    ) -> TlsplReadResult<Self>
    where
        Self: Sized + 'tlspl,
    {
        let length = ContentLengthLength::read_content_len_available(reader)?;
        let mut amt_read = 0usize;
        let mut values = std::collections::HashSet::new();
        let before = reader.remaining();
        let mut reader = reader.enter()?;
        while amt_read < length {
            let prev = amt_read;
            let item = V::tlspl_deserialize_from(&mut reader)?;
            amt_read += item.tlspl_serialized_len();
            if amt_read == prev {
                return Err(TlsplReadError::ZeroSizedCollectionElement);
            }

            let is_new = values.insert(item);
            if !is_new {
                return Err(TlsplReadError::DuplicateSetValue);
            }
        }

        content_length_sanity_check(length, before.zip(reader.remaining()), amt_read)?;

        Ok(values)
    }
}

impl<V: TlsplSize> TlsplSize for std::collections::BTreeSet<V> {
    #[inline]
    fn tlspl_serialized_len(&self) -> usize {
        let cl = self.iter().map(V::tlspl_serialized_len).sum();
        ContentLengthLength::from_content_len(cl) as u8 as usize + cl
    }
}

/// Wire contract: elements are encoded in strictly ascending order, duplicate-free.
/// Decoding enforces this canonical order so that `encode(decode(bytes)) == bytes`.
impl<V: TlsplSerialize> TlsplSerialize for std::collections::BTreeSet<V> {
    #[inline]
    fn tlspl_serialize_to<W: parsio::Write>(&self, writer: &mut W) -> TlsplWriteResult<usize> {
        let cl = self.iter().map(V::tlspl_serialized_len).sum();
        let cl_len = ContentLengthLength::from_content_len(cl);
        let written = self
            .iter()
            .try_fold(cl_len.write_content_len(cl, writer)?, |acc, item| {
                item.tlspl_serialize_to(writer).map(|il| acc + il)
            })?;

        debug_assert_eq!(written, self.tlspl_serialized_len(), "Write mismatch");

        Ok(written)
    }
}

/// Wire contract: elements must arrive in strictly ascending order, duplicate-free.
/// Unsorted or duplicate input is rejected as non-canonical so bytewise roundtrip holds.
impl<'tlspl, V: TlsplDeserialize<'tlspl> + Ord + 'tlspl> TlsplDeserialize<'tlspl>
    for std::collections::BTreeSet<V>
{
    #[inline]
    fn tlspl_deserialize_from<'a, R: parsio::Read<'tlspl>>(
        reader: &mut DepthAwareReaderGuard<'_, R>,
    ) -> TlsplReadResult<Self>
    where
        Self: Sized + 'tlspl,
    {
        let length = ContentLengthLength::read_content_len_available(reader)?;
        let mut amt_read = 0usize;
        let mut values = std::collections::BTreeSet::new();
        let before = reader.remaining();
        let mut reader = reader.enter()?;
        while amt_read < length {
            let prev = amt_read;
            let item = V::tlspl_deserialize_from(&mut reader)?;
            amt_read += item.tlspl_serialized_len();
            if amt_read == prev {
                return Err(TlsplReadError::ZeroSizedCollectionElement);
            }

            if let Some(last) = values.last() {
                match item.cmp(last) {
                    Ordering::Less => return Err(TlsplReadError::UnsortedSetValue),
                    Ordering::Equal => return Err(TlsplReadError::DuplicateSetValue),
                    Ordering::Greater => {}
                }
            }
            values.insert(item);
        }

        content_length_sanity_check(length, before.zip(reader.remaining()), amt_read)?;

        Ok(values)
    }
}

impl<K: TlsplSize, V: TlsplSize> TlsplSize for std::collections::HashMap<K, V> {
    #[inline]
    fn tlspl_serialized_len(&self) -> usize {
        let cl = self
            .iter()
            .map(|(k, v)| k.tlspl_serialized_len() + v.tlspl_serialized_len())
            .sum();
        let cll = ContentLengthLength::from_content_len(cl);
        cll as u8 as usize + cl
    }
}

impl<K: TlsplSerialize, V: TlsplSerialize> TlsplSerialize for std::collections::HashMap<K, V> {
    #[inline]
    fn tlspl_serialize_to<W: parsio::Write>(&self, writer: &mut W) -> TlsplWriteResult<usize> {
        let cl = self
            .iter()
            .map(|(k, v)| k.tlspl_serialized_len() + v.tlspl_serialized_len())
            .sum();
        let cll = ContentLengthLength::from_content_len(cl);
        let mut written = cll.write_content_len(cl, writer)?;
        for pair in self.iter() {
            written += pair.tlspl_serialize_to(writer)?
        }

        Ok(written)
    }
}

impl<
    'tlspl,
    K: TlsplDeserialize<'tlspl> + 'tlspl + std::hash::Hash + Eq,
    V: TlsplDeserialize<'tlspl> + 'tlspl,
> TlsplDeserialize<'tlspl> for std::collections::HashMap<K, V>
{
    #[inline]
    fn tlspl_deserialize_from<'a, R: crate::io::Read<'tlspl>>(
        reader: &mut DepthAwareReaderGuard<'_, R>,
    ) -> TlsplReadResult<Self>
    where
        Self: Sized + 'tlspl,
    {
        let length = ContentLengthLength::read_content_len_available(reader)?;
        let mut amt_read = 0usize;
        let mut pairs = Self::default();
        let before = reader.remaining();
        let mut reader = reader.enter()?;

        while amt_read < length {
            let prev = amt_read;
            let k = K::tlspl_deserialize_from(&mut reader)?;
            let v = V::tlspl_deserialize_from(&mut reader)?;

            amt_read += k.tlspl_serialized_len() + v.tlspl_serialized_len();

            if amt_read == prev {
                return Err(TlsplReadError::ZeroSizedCollectionElement);
            }

            if pairs.insert(k, v).is_some() {
                return Err(TlsplReadError::DuplicateMapKey);
            }
        }

        content_length_sanity_check(length, before.zip(reader.remaining()), amt_read)?;

        Ok(pairs)
    }
}

impl<K: TlsplSize, V: TlsplSize> TlsplSize for std::collections::BTreeMap<K, V> {
    #[inline]
    fn tlspl_serialized_len(&self) -> usize {
        let cl = self
            .iter()
            .map(|(k, v)| k.tlspl_serialized_len() + v.tlspl_serialized_len())
            .sum();
        let cll = ContentLengthLength::from_content_len(cl);
        cll as u8 as usize + cl
    }
}

/// Wire contract: entries are encoded in strictly ascending key order, duplicate-free.
/// Decoding enforces this canonical order so that `encode(decode(bytes)) == bytes`.
impl<K: TlsplSerialize, V: TlsplSerialize> TlsplSerialize for std::collections::BTreeMap<K, V> {
    #[inline]
    fn tlspl_serialize_to<W: parsio::Write>(&self, writer: &mut W) -> TlsplWriteResult<usize> {
        let cl = self
            .iter()
            .map(|(k, v)| k.tlspl_serialized_len() + v.tlspl_serialized_len())
            .sum();
        let cll = ContentLengthLength::from_content_len(cl);
        let mut written = cll.write_content_len(cl, writer)?;
        for pair in self.iter() {
            written += pair.tlspl_serialize_to(writer)?
        }

        Ok(written)
    }
}

/// Wire contract: keys must arrive in strictly ascending order, duplicate-free.
/// Unsorted or duplicate input is rejected as non-canonical so bytewise roundtrip holds.
impl<'tlspl, K: TlsplDeserialize<'tlspl> + 'tlspl + Ord, V: TlsplDeserialize<'tlspl> + 'tlspl>
    TlsplDeserialize<'tlspl> for std::collections::BTreeMap<K, V>
{
    #[inline]
    fn tlspl_deserialize_from<'a, R: crate::io::Read<'tlspl>>(
        reader: &mut DepthAwareReaderGuard<'_, R>,
    ) -> TlsplReadResult<Self>
    where
        Self: Sized + 'tlspl,
    {
        let length = ContentLengthLength::read_content_len_available(reader)?;
        let mut amt_read = 0usize;
        let mut pairs = Self::default();
        let before = reader.remaining();
        let mut reader = reader.enter()?;
        while amt_read < length {
            let prev = amt_read;
            let k = K::tlspl_deserialize_from(&mut reader)?;
            let v = V::tlspl_deserialize_from(&mut reader)?;

            amt_read += k.tlspl_serialized_len() + v.tlspl_serialized_len();

            if amt_read == prev {
                return Err(TlsplReadError::ZeroSizedCollectionElement);
            }

            if let Some((last, _)) = pairs.last_key_value() {
                match k.cmp(last) {
                    Ordering::Less => return Err(TlsplReadError::UnsortedMapKey),
                    Ordering::Equal => return Err(TlsplReadError::DuplicateMapKey),
                    Ordering::Greater => {}
                }
            }
            pairs.insert(k, v);
        }

        content_length_sanity_check(length, before.zip(reader.remaining()), amt_read)?;

        Ok(pairs)
    }
}

macro_rules! tuple_impls {
    ($($len:tt => ($($n:tt $g:ident)+))+) => {
        $(
            impl<$($g),+> TlsplSize for ($($g,)+)
            where
                $($g: TlsplSize,)+
            {
                #[inline]
                fn tlspl_serialized_len(&self) -> usize {
                    $(self.$n.tlspl_serialized_len() + )+ 0
                }
            }

            impl<$($g),+> TlsplSerialize for ($($g,)+)
            where
                $($g: TlsplSerialize,)+
            {
                #[inline]
                fn tlspl_serialize_to<W: crate::io::Write>(&self, writer: &mut W) -> TlsplWriteResult<usize> {
                    Ok($(self.$n.tlspl_serialize_to(writer)? + )+ 0)
                }
            }

            impl<'tlspl, $($g),+> TlsplDeserialize<'tlspl> for ($($g),+)
            where
                $($g: TlsplDeserialize<'tlspl> + 'tlspl),+
            {
                #[inline]
                fn tlspl_deserialize_from<R: crate::io::Read<'tlspl>>(reader: &mut DepthAwareReaderGuard<'_, R>) -> TlsplReadResult<Self> {
                    Ok((
                        $($g::tlspl_deserialize_from(reader)?,)+
                    ))
                }
            }
        )+
    };
}

tuple_impls! {
    2 => (0 A 1 B)
    3 => (0 A 1 B 2 C)
    4 => (0 A 1 B 2 C 3 D)
    5 => (0 A 1 B 2 C 3 D 4 E)
}

#[cfg(test)]
mod tests {
    use std::collections::{BTreeMap, BTreeSet};

    use crate::{TlsplDeserialize, TlsplSerialize, error::TlsplReadError, io::DepthAwareReader};

    fn decode<'tlspl, T: TlsplDeserialize<'tlspl> + 'tlspl>(
        bytes: &'tlspl [u8],
    ) -> Result<T, TlsplReadError> {
        let mut reader = DepthAwareReader::from_reader(bytes);
        let mut guard = reader.enter()?;
        T::tlspl_deserialize_from_complete(&mut guard)
    }

    #[test]
    fn btree_set_empty_roundtrips_bytewise() {
        let bytes = [0u8];
        let value = decode::<BTreeSet<u16>>(&bytes).expect("decode empty set");
        assert_eq!(value, BTreeSet::new());
        assert_eq!(value.tlspl_serialize().expect("encode"), bytes);
    }

    #[test]
    fn btree_set_single_element_roundtrips_bytewise() {
        let bytes = [2u8, 0x00, 0x07];
        let value = decode::<BTreeSet<u16>>(&bytes).expect("decode singleton");
        assert_eq!(value, BTreeSet::from([7]));
        assert_eq!(value.tlspl_serialize().expect("encode"), bytes);
    }

    #[test]
    fn btree_set_sorted_input_roundtrips_bytewise() {
        let bytes = [4u8, 0x00, 0x01, 0x00, 0x03];
        let value = decode::<BTreeSet<u16>>(&bytes).expect("decode sorted set");
        assert_eq!(value, BTreeSet::from([1, 3]));
        assert_eq!(value.tlspl_serialize().expect("encode"), bytes);
    }

    #[test]
    fn btree_set_unsorted_input_is_rejected() {
        let bytes = [4u8, 0x00, 0x03, 0x00, 0x01];
        assert!(matches!(
            decode::<BTreeSet<u16>>(&bytes),
            Err(TlsplReadError::UnsortedSetValue)
        ));
        // Out-of-order after several valid entries, too.
        let bytes = [6u8, 0x00, 0x01, 0x00, 0x05, 0x00, 0x03];
        assert!(matches!(
            decode::<BTreeSet<u16>>(&bytes),
            Err(TlsplReadError::UnsortedSetValue)
        ));
    }

    #[test]
    fn btree_set_duplicate_input_is_rejected() {
        let bytes = [4u8, 0x00, 0x01, 0x00, 0x01];
        assert!(matches!(
            decode::<BTreeSet<u16>>(&bytes),
            Err(TlsplReadError::DuplicateSetValue)
        ));
    }

    #[test]
    fn btree_set_ordering_error_is_clean() {
        // Out-of-order element: the ordering error surfaces, no panic or partial output is
        // produced.
        let bytes = [4u8, 0x00, 0x03, 0x00, 0x01];
        assert!(decode::<BTreeSet<u16>>(&bytes).is_err());
        // A fresh decode of valid input still works.
        let valid = [4u8, 0x00, 0x01, 0x00, 0x03];
        assert_eq!(
            decode::<BTreeSet<u16>>(&valid).expect("valid decode"),
            BTreeSet::from([1, 3])
        );
    }

    #[test]
    fn btree_map_empty_roundtrips_bytewise() {
        let bytes = [0u8];
        let value = decode::<BTreeMap<u16, u16>>(&bytes).expect("decode empty map");
        assert_eq!(value, BTreeMap::new());
        assert_eq!(value.tlspl_serialize().expect("encode"), bytes);
    }

    #[test]
    fn btree_map_single_entry_roundtrips_bytewise() {
        let bytes = [4u8, 0x00, 0x07, 0x00, 0x09];
        let value = decode::<BTreeMap<u16, u16>>(&bytes).expect("decode singleton map");
        assert_eq!(value, BTreeMap::from([(7, 9)]));
        assert_eq!(value.tlspl_serialize().expect("encode"), bytes);
    }

    #[test]
    fn btree_map_sorted_input_roundtrips_bytewise() {
        let bytes = [8u8, 0x00, 0x01, 0x00, 0x0A, 0x00, 0x03, 0x00, 0x1E];
        let value = decode::<BTreeMap<u16, u16>>(&bytes).expect("decode sorted map");
        assert_eq!(value, BTreeMap::from([(1, 10), (3, 30)]));
        assert_eq!(value.tlspl_serialize().expect("encode"), bytes);
    }

    #[test]
    fn btree_map_unsorted_keys_are_rejected() {
        let bytes = [8u8, 0x00, 0x03, 0x00, 0x1E, 0x00, 0x01, 0x00, 0x0A];
        assert!(matches!(
            decode::<BTreeMap<u16, u16>>(&bytes),
            Err(TlsplReadError::UnsortedMapKey)
        ));
        // Out-of-order after several valid entries, too.
        let bytes = [
            12u8, 0x00, 0x01, 0x00, 0x0A, 0x00, 0x05, 0x00, 0x14, 0x00, 0x03, 0x00, 0x1E,
        ];
        assert!(matches!(
            decode::<BTreeMap<u16, u16>>(&bytes),
            Err(TlsplReadError::UnsortedMapKey)
        ));
    }

    #[test]
    fn btree_map_duplicate_keys_are_rejected() {
        let bytes = [8u8, 0x00, 0x01, 0x00, 0x0A, 0x00, 0x01, 0x00, 0x1E];
        assert!(matches!(
            decode::<BTreeMap<u16, u16>>(&bytes),
            Err(TlsplReadError::DuplicateMapKey)
        ));
    }

    #[test]
    fn btree_map_ordering_error_is_clean() {
        let bytes = [8u8, 0x00, 0x03, 0x00, 0x1E, 0x00, 0x01, 0x00, 0x0A];
        assert!(decode::<BTreeMap<u16, u16>>(&bytes).is_err());
        let valid = [8u8, 0x00, 0x01, 0x00, 0x0A, 0x00, 0x03, 0x00, 0x1E];
        assert_eq!(
            decode::<BTreeMap<u16, u16>>(&valid).expect("valid decode"),
            BTreeMap::from([(1, 10), (3, 30)])
        );
    }
}
