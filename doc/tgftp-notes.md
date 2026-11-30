# NWS tgftp server notes


# HTTPS Access

There is an https enpoint now? Looks promising!

https://tgftp.nws.noaa.gov/SL.us008001/DF.of/DC.radar/

# FTP Access

ftp://tgftp.nws.noaa.gov/


https://www.weather.gov/tg/anonymous
https://www.weather.gov/datamgmt/tgftpfilereference
https://www.nco.ncep.noaa.gov/pmb/products/
https://www.roc.noaa.gov/WSR88D/Level_III/Level3Info.aspx
https://www.roc.noaa.gov/WSR88D/BuildInfo/Files.aspx


DNS resolves seem really slow sometimes, maybe that is why the android app is loading radar slowly?

Rules: the server's current access notice is in [tgftp-readme.txt](tgftp-readme.txt)
(`readme.txt` at the FTP root, fetched 2026-11-29). In short:
 * don't poll more often than the data changes
 * don't open many concurrent sessions (at most 20 per customer)
 * don't use `ls` constantly
 * sessions are limited to 30 minutes, and the server drops sessions idle for 5 minutes

An older copy of these notes also asked for a reachable email address as the
anonymous password; the current notice doesn't mention it.
