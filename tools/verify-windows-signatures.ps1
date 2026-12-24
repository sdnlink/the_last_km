# AM-CONTRACT SIGN-VERIFY: 每种扩展恰好一个非空文件，Authenticode 为 Valid 且有签名及时间戳证书；失败阻止发布，通过保存 SHA256 和签名回执。
param(
    [Parameter(Mandatory=$true)][string]$Directory,
    [string[]]$Extensions=@('.exe','.msi'),
    [string]$Receipt='artifacts/windows-signatures.json'
)
$ErrorActionPreference='Stop'
$receipts=@()
foreach ($extension in $Extensions) {
    $files=@(Get-ChildItem -LiteralPath $Directory -File | Where-Object { $_.Extension -eq $extension })
    if ($files.Count -ne 1 -or $files[0].Length -eq 0) { throw "Expected one nonempty $extension file in $Directory" }
    $file=$files[0]
    $signature=Get-AuthenticodeSignature -LiteralPath $file.FullName
    if ($signature.Status -ne 'Valid' -or !$signature.SignerCertificate -or !$signature.TimeStamperCertificate) {
        throw "Invalid or untimestamped signature: $($file.Name), $($signature.Status)"
    }
    $receipts+=@{file=$file.Name;sha256=(Get-FileHash -LiteralPath $file.FullName -Algorithm SHA256).Hash;signer=$signature.SignerCertificate.Subject;thumbprint=$signature.SignerCertificate.Thumbprint;timestamp=$signature.TimeStamperCertificate.Subject}
}
New-Item -ItemType Directory -Force (Split-Path -Parent $Receipt) | Out-Null
ConvertTo-Json -InputObject $receipts -Depth 5 | Set-Content -LiteralPath $Receipt -Encoding utf8
