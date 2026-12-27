// SPDX-License-Identifier: GPL-3.0-or-later

/// Makes an enum of settings that have a fixed name in the file.
macro_rules! codes {
    ($(#[$about:meta])* $name:ident { $($(#[$doc:meta])* $variant:ident = $code:literal,)* }) => {
        $(#[$about])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum $name {
            $($(#[$doc])* $variant,)*
        }

        impl $name {
            /// In the order that the radio offers them.
            pub const ALL: &[$name] = &[$($name::$variant,)*];

            pub(crate) fn code(self) -> &'static str {
                match self {
                    $($name::$variant => $code,)*
                }
            }

            pub(crate) fn parse(code: &str) -> Option<$name> {
                Self::ALL.iter().copied().find(|value| value.code() == code)
            }
        }
    };
}

pub(crate) use codes;
