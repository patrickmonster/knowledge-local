use std::{ffi::c_void, io, mem::size_of, ptr::null_mut};
use tokio::net::windows::named_pipe::{NamedPipeServer, ServerOptions};
use windows_sys::Win32::{
    Foundation::{CloseHandle, ERROR_INSUFFICIENT_BUFFER, HANDLE, LocalFree},
    Security::{
        Authorization::{
            ConvertSidToStringSidW, ConvertStringSecurityDescriptorToSecurityDescriptorW,
        },
        GetTokenInformation, SECURITY_ATTRIBUTES, TOKEN_QUERY, TOKEN_USER, TokenUser,
    },
    Storage::FileSystem::FILE_ALL_ACCESS,
    System::Threading::{GetCurrentProcess, OpenProcessToken},
};

struct Token(HANDLE);

impl Drop for Token {
    fn drop(&mut self) {
        // OpenProcessToken 또는 CreateRestrictedToken이 새 핸들의 소유권을 넘긴다.
        unsafe { CloseHandle(self.0) };
    }
}

struct LocalAllocation(*mut c_void);

impl Drop for LocalAllocation {
    fn drop(&mut self) {
        // Win32 변환 함수가 LocalAlloc으로 할당한 메모리를 해제한다.
        unsafe { LocalFree(self.0) };
    }
}

fn process_token(access: u32) -> io::Result<Token> {
    let mut token = null_mut();
    // 토큰을 현재 스레드의 가장 토큰 대신 애플리케이션 프로세스에서 조회한다.
    if unsafe { OpenProcessToken(GetCurrentProcess(), access, &mut token) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(Token(token))
}

fn account_sid(token: &Token) -> io::Result<String> {
    let mut bytes = 0;
    // 첫 호출은 토큰 정보를 저장할 버퍼 크기를 조회한다.
    let result = unsafe { GetTokenInformation(token.0, TokenUser, null_mut(), 0, &mut bytes) };
    if result == 0 {
        let error = io::Error::last_os_error();
        if error.raw_os_error() != Some(ERROR_INSUFFICIENT_BUFFER as i32) {
            return Err(error);
        }
    }
    if (bytes as usize) < size_of::<TOKEN_USER>() {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "사용자 SID 누락",
        ));
    }
    let mut buffer = vec![0usize; (bytes as usize).div_ceil(size_of::<usize>())];
    let mut sid_text = null_mut();
    // 정렬된 버퍼는 TOKEN_USER와 SID를 포함하며 문자열 변환 종료까지 살아 있다.
    unsafe {
        if GetTokenInformation(
            token.0,
            TokenUser,
            buffer.as_mut_ptr().cast(),
            bytes,
            &mut bytes,
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        if ConvertSidToStringSidW(user.User.Sid, &mut sid_text) == 0 {
            return Err(io::Error::last_os_error());
        }
        let _sid_text = LocalAllocation(sid_text.cast());
        let mut length = 0;
        while *sid_text.add(length) != 0 {
            length += 1;
        }
        String::from_utf16(std::slice::from_raw_parts(sid_text, length))
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(Some(0)).collect()
}

pub fn open(name: &str, first: bool) -> io::Result<NamedPipeServer> {
    let sid = account_sid(&process_token(TOKEN_QUERY)?)?;
    // 상승된 토큰의 기본 소유자가 관리자 그룹이어도 현재 사용자 SID를 명시한다.
    let rule = wide(&format!(
        "O:{sid}D:P(A;;{FILE_ALL_ACCESS:#x};;;{sid})(A;;{FILE_ALL_ACCESS:#x};;;SY)"
    ));
    let mut descriptor = null_mut();
    // 보안 설명자는 생성 호출 동안 유효하며 이후 해제된다.
    unsafe {
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            rule.as_ptr(),
            1,
            &mut descriptor,
            null_mut(),
        ) == 0
        {
            return Err(io::Error::last_os_error());
        }
        let descriptor = LocalAllocation(descriptor);
        let mut attrs = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: descriptor.0,
            bInheritHandle: 0,
        };
        ServerOptions::new()
            .first_pipe_instance(first)
            .reject_remote_clients(true)
            .create_with_security_attributes_raw(
                name,
                (&mut attrs as *mut SECURITY_ATTRIBUTES).cast(),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{os::windows::io::AsRawHandle, ptr::null, time::Duration};
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::windows::named_pipe::ClientOptions,
    };
    use windows_sys::Win32::{
        Foundation::{ERROR_ACCESS_DENIED, ERROR_SUCCESS, LUID},
        Security::{
            Authorization::{
                AUTHZ_ACCESS_REPLY, AUTHZ_ACCESS_REQUEST, AUTHZ_RM_FLAG_NO_AUDIT,
                AUTHZ_SKIP_TOKEN_GROUPS, AuthzAccessCheck, AuthzFreeContext,
                AuthzFreeResourceManager, AuthzInitializeContextFromSid,
                AuthzInitializeResourceManager, ConvertStringSidToSidW, GetSecurityInfo,
                SE_FILE_OBJECT,
            },
            CreateRestrictedToken, DACL_SECURITY_INFORMATION, DISABLE_MAX_PRIVILEGE,
            GROUP_SECURITY_INFORMATION, ImpersonateLoggedOnUser, OWNER_SECURITY_INFORMATION,
            RevertToSelf, SID_AND_ATTRIBUTES, TOKEN_DUPLICATE,
        },
        Storage::FileSystem::{FILE_GENERIC_READ, FILE_GENERIC_WRITE},
    };

    const OTHER_USER_SID: &str = "S-1-5-21-424242-424242-424242-1001";

    fn sid_memory(value: &str) -> io::Result<LocalAllocation> {
        let value = wide(value);
        let mut sid = null_mut();
        // 테스트 SID만 메모리에 파싱하며 Windows 계정을 만들지 않는다.
        if unsafe { ConvertStringSidToSidW(value.as_ptr(), &mut sid) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(LocalAllocation(sid))
    }

    fn pipe_descriptor(pipe: &NamedPipeServer) -> io::Result<LocalAllocation> {
        let mut descriptor = null_mut();
        // 실제 커널 파이프 핸들에서 소유자와 DACL을 읽는다.
        let result = unsafe {
            GetSecurityInfo(
                pipe.as_raw_handle(),
                SE_FILE_OBJECT,
                OWNER_SECURITY_INFORMATION | GROUP_SECURITY_INFORMATION | DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                null_mut(),
                null_mut(),
                &mut descriptor,
            )
        };
        if result != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(result as i32));
        }
        Ok(LocalAllocation(descriptor))
    }

    fn access_for_sid(
        descriptor: &LocalAllocation,
        sid: &LocalAllocation,
    ) -> io::Result<(u32, u32)> {
        struct ResourceManager(HANDLE);
        impl Drop for ResourceManager {
            fn drop(&mut self) {
                unsafe { AuthzFreeResourceManager(self.0) };
            }
        }
        struct ClientContext(HANDLE);
        impl Drop for ClientContext {
            fn drop(&mut self) {
                unsafe { AuthzFreeContext(self.0) };
            }
        }
        let mut manager = null_mut();
        // 로컬 식별자에서 Authz 컨텍스트를 만들며 계정 조회나 감사 설정은 사용하지 않는다.
        unsafe {
            if AuthzInitializeResourceManager(
                AUTHZ_RM_FLAG_NO_AUDIT,
                None,
                None,
                None,
                null(),
                &mut manager,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let manager = ResourceManager(manager);
            let mut context = null_mut();
            if AuthzInitializeContextFromSid(
                AUTHZ_SKIP_TOKEN_GROUPS,
                sid.0,
                manager.0,
                null(),
                LUID::default(),
                null(),
                &mut context,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let context = ClientContext(context);
            let request = AUTHZ_ACCESS_REQUEST {
                DesiredAccess: FILE_GENERIC_READ | FILE_GENERIC_WRITE,
                ..Default::default()
            };
            let mut granted = 0;
            let mut error = 0;
            let mut reply = AUTHZ_ACCESS_REPLY {
                ResultListLength: 1,
                GrantedAccessMask: &mut granted,
                Error: &mut error,
                ..Default::default()
            };
            if AuthzAccessCheck(
                0,
                context.0,
                &request,
                null_mut(),
                descriptor.0,
                null(),
                0,
                &mut reply,
                null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            Ok((error, granted))
        }
    }

    fn restricted_client_error(name: String) -> io::Result<i32> {
        let owner = process_token(TOKEN_QUERY | TOKEN_DUPLICATE)?;
        let sids = ["S-1-1-0", "S-1-5-11", "S-1-5-32-545", OTHER_USER_SID]
            .map(sid_memory)
            .into_iter()
            .collect::<io::Result<Vec<_>>>()?;
        let restrictions: Vec<_> = sids
            .iter()
            .map(|sid| SID_AND_ATTRIBUTES {
                Sid: sid.0,
                Attributes: 0,
            })
            .collect();
        let mut restricted = null_mut();
        // 제한 SID 목록에 소유자 SID가 없고, 권한을 추가하지 않는 토큰을 만든다.
        unsafe {
            if CreateRestrictedToken(
                owner.0,
                DISABLE_MAX_PRIVILEGE,
                0,
                null(),
                0,
                null(),
                restrictions.len() as u32,
                restrictions.as_ptr(),
                &mut restricted,
            ) == 0
            {
                return Err(io::Error::last_os_error());
            }
            let restricted = Token(restricted);
            if ImpersonateLoggedOnUser(restricted.0) == 0 {
                return Err(io::Error::last_os_error());
            }
            let attempt = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .open(name);
            if RevertToSelf() == 0 {
                return Err(io::Error::last_os_error());
            }
            match attempt {
                Ok(_) => Ok(ERROR_SUCCESS as i32),
                Err(error) => error.raw_os_error().ok_or(error),
            }
        }
    }

    #[tokio::test]
    async fn named_pipe_account_isolation() -> anyhow::Result<()> {
        let name = format!(r"\\.\pipe\knowledge-account-test-{}", uuid::Uuid::new_v4());
        let mut server = open(&name, true)?;
        let descriptor = pipe_descriptor(&server)?;
        let owner = account_sid(&process_token(TOKEN_QUERY)?)?;
        assert_ne!(owner, OTHER_USER_SID);
        let access = FILE_GENERIC_READ | FILE_GENERIC_WRITE;
        assert_eq!(
            access_for_sid(&descriptor, &sid_memory(&owner)?)?,
            (ERROR_SUCCESS, access)
        );
        assert_eq!(
            access_for_sid(&descriptor, &sid_memory(OTHER_USER_SID)?)?,
            (ERROR_ACCESS_DENIED, 0)
        );

        let restricted_name = name.clone();
        let denial = std::thread::spawn(move || restricted_client_error(restricted_name))
            .join()
            .expect("제한 토큰 테스트 스레드")?;
        assert_eq!(denial, ERROR_ACCESS_DENIED as i32);

        let mut client = ClientOptions::new().open(&name)?;
        let mut next = open(&name, false)?;
        let mut second = ClientOptions::new().open(&name)?;
        tokio::time::timeout(Duration::from_secs(5), async {
            server.connect().await?;
            next.connect().await?;
            client.write_all(b"first").await?;
            second.write_all(b"next").await?;
            let mut first_buffer = [0; 5];
            let mut second_buffer = [0; 4];
            server.read_exact(&mut first_buffer).await?;
            next.read_exact(&mut second_buffer).await?;
            assert_eq!(&first_buffer, b"first");
            assert_eq!(&second_buffer, b"next");
            Ok::<(), io::Error>(())
        })
        .await??;
        Ok(())
    }
}
